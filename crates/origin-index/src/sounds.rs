//! Timed semantic sound retrieval. Each complete ten-second window is a checkpoint.
use super::{
    Stop,
    store::{Writer, identity, reader, stamp},
};
use anyhow::{Context, Result, ensure};
use rusqlite::params;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Default, Serialize)]
pub struct Counts {
    pub encoded: usize,
    pub skipped: usize,
    pub failed: usize,
}

pub fn index(
    db: &Path,
    root: &Path,
    model: &str,
    videos: bool,
    stop: &Stop,
    mut encode: impl FnMut(&[f32]) -> Result<Vec<f32>>,
    mut notify: impl FnMut(usize, usize),
) -> Result<Counts> {
    let root = root.canonicalize()?;
    let key = identity(&root)?;
    let writer = Writer::open(db)?;
    let db = &writer.db;
    let id: i64 = db.query_row(
        "SELECT id FROM roots WHERE path=?1 AND identity=?2",
        params![root.to_str(), key],
        |r| r.get(0),
    )?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS sound_windows(
        asset INTEGER REFERENCES assets(id) ON DELETE CASCADE,digest TEXT NOT NULL,model TEXT NOT NULL,
        at_ms INTEGER NOT NULL,vector BLOB NOT NULL,wave BLOB NOT NULL,PRIMARY KEY(asset,model,at_ms));
        CREATE INDEX IF NOT EXISTS sound_copy ON sound_windows(digest,model,at_ms);
        CREATE TRIGGER IF NOT EXISTS reset_sound AFTER UPDATE OF sha256 ON assets
        WHEN NEW.state='ready' BEGIN DELETE FROM sound_windows WHERE asset=NEW.id AND digest<>NEW.sha256; END;")?;
    let mut stmt=db.prepare("SELECT id,relative_path,bytes,modified_ns,sha256,coalesce(json_extract(metadata,'$.duration_ms'),1)
        FROM assets WHERE root_id=?1 AND state='ready' AND json_extract(metadata,'$.audio_codec') IS NOT NULL
        AND (?2 OR json_extract(metadata,'$.kind')='audio') ORDER BY id")?;
    let items = stmt
        .query_map(params![id, videos], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, u64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, u64>(5)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let total = items.len();
    let mut counts = Counts::default();
    notify(0, total);
    for (i, (asset, name, len, modified, digest, ms)) in items.into_iter().enumerate() {
        let path = root.join(name);
        let expected = (len, modified);
        for t in (0..ms.max(1)).step_by(10000) {
            stop.check()?;
            if db.prepare_cached("SELECT 1 FROM sound_windows WHERE asset=?1 AND model=?2 AND at_ms=?3 AND digest=?4")?.exists(params![asset,model,t,digest])?{
                counts.skipped+=1;
                continue;
            }
            ensure!(
                identity(&root)? == key && stamp(&path)? == expected,
                "source changed, refresh the catalog"
            );
            let reused=db.prepare_cached("INSERT INTO sound_windows(asset,digest,model,at_ms,vector,wave)
                SELECT ?1,digest,model,at_ms,vector,wave FROM sound_windows WHERE digest=?2 AND model=?3 AND at_ms=?4 LIMIT 1")?
                .execute(params![asset,digest,model,t])?;
            if reused > 0 {
                counts.skipped += 1;
                continue;
            }
            let Ok(pcm) = origin_media::audio::excerpt(&path, t) else {
                counts.failed += 1;
                break;
            };
            if !pcm.iter().any(|v| v.abs() > 1e-7) {
                continue;
            }
            let v = encode(&pcm)?;
            super::visual::check(&v)?;
            let blob: Vec<u8> = v.into_iter().flat_map(f32::to_le_bytes).collect();
            let wave: Vec<u8> = pcm
                .chunks(pcm.len().div_ceil(96))
                .map(|part| (part.iter().fold(0f32, |m, s| m.max(s.abs())) * 255.) as u8)
                .collect();
            ensure!(stamp(&path)? == expected, "source changed while encoding");
            db.execute(
                "INSERT OR REPLACE INTO sound_windows VALUES(?1,?2,?3,?4,?5,?6)",
                params![asset, digest, model, t, blob, wave],
            )?;
            counts.encoded += 1;
        }
        notify(i + 1, total);
    }
    Ok(counts)
}

#[derive(Serialize, Debug)]
pub struct Hit {
    pub asset_id: i64,
    pub path: PathBuf,
    pub at_ms: u64,
    pub score: f32,
    pub locations: usize,
    #[serde(skip)]
    pub wave: Vec<u8>,
}

pub fn search(db: &Path, model: &str, q: &[f32], limit: usize) -> Result<Vec<Hit>> {
    super::visual::check(q)?;
    ensure!((1..=100).contains(&limit), "invalid result count");
    let db = reader(db)?;
    ensure!(
        db.table_exists(None, "sound_windows")?,
        "Run index-sounds or refresh the folder with CLAP enabled."
    );
    let mut stmt = db.prepare(
        "WITH coverage AS (
        SELECT s.digest,s.asset,count(*) AS windows
        FROM sound_windows s JOIN assets a ON a.id=s.asset AND a.sha256=s.digest
        WHERE a.state='ready' AND s.model=?1 GROUP BY s.digest,s.asset),
        copies AS (
        SELECT digest,asset AS first_asset,count(*) OVER (PARTITION BY digest) AS locations,
        row_number() OVER (PARTITION BY digest ORDER BY windows DESC,asset) AS priority FROM coverage)
        SELECT s.asset,r.path,a.relative_path,s.at_ms,s.vector,s.wave,c.locations
        FROM copies c JOIN sound_windows s ON s.asset=c.first_asset AND s.digest=c.digest
        JOIN assets a ON a.id=s.asset JOIN roots r ON r.id=a.root_id
        WHERE c.priority=1 AND s.model=?1 ORDER BY s.asset,s.at_ms",
    )?;
    let mut rows = stmt.query([model])?;
    let mut top = Vec::<Hit>::new();
    while let Some(row) = rows.next()? {
        let data = row.get_ref(4)?.as_blob().context("invalid vector")?;
        ensure!(data.len() == q.len() * 4, "wrong vector size");
        let score = data
            .as_chunks::<4>()
            .0
            .iter()
            .zip(q)
            .map(|(x, y)| f32::from_le_bytes(*x) * y)
            .sum::<f32>();
        let id = row.get(0)?;
        if let Some(pos) = top.iter().position(|h| h.asset_id == id) {
            if top[pos].score >= score {
                continue;
            }
            top.remove(pos);
        }
        let pos = top.partition_point(|hit| hit.score >= score);
        if pos < limit {
            top.insert(
                pos,
                Hit {
                    asset_id: id,
                    path: Path::new(&row.get::<_, String>(1)?).join(row.get::<_, String>(2)?),
                    at_ms: row.get(3)?,
                    score,
                    wave: row.get(5)?,
                    locations: row.get(6)?,
                },
            );
            top.truncate(limit);
        }
    }
    Ok(top)
}

pub fn wave(db: &Path, asset: i64, model: &str) -> Result<Option<Vec<u8>>> {
    use rusqlite::OptionalExtension;
    let db = reader(db)?;
    if !db.table_exists(None, "sound_windows")? {
        return Ok(None);
    }
    Ok(db
        .query_row(
            "SELECT s.wave FROM sound_windows s JOIN assets a ON a.id=s.asset AND a.sha256=s.digest
        WHERE s.asset=?1 AND s.model=?2 AND s.at_ms=0 AND a.state='ready'",
            params![asset, model],
            |r| r.get(0),
        )
        .optional()?)
}

#[test]
fn checkpoint_sound_windows() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("test.db");
    let wav = tmp.path().join("test.wav");
    assert!(
        std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=330:duration=10.5"
            ])
            .arg(&wav)
            .status()?
            .success()
    );
    std::fs::copy(&wav, tmp.path().join("duplicate.wav"))?;
    super::index(tmp.path(), &db, 1, false, |_| {})?;
    let run = || {
        index(
            &db,
            tmp.path(),
            "test",
            false,
            &Stop::default(),
            |pcm| {
                Ok(if pcm.len() == 480000 {
                    vec![1., 0.]
                } else {
                    vec![0., 1.]
                })
            },
            |_, _| {},
        )
    };
    assert_eq!(run()?.encoded, 2);
    assert_eq!(run()?.skipped, 4);
    let hits = search(&db, "test", &[0., 1.], 5)?;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].at_ms, 10000);
    assert_eq!(hits[0].locations, 2);
    assert_eq!(hits[0].wave.len(), 96);
    Ok(())
}
