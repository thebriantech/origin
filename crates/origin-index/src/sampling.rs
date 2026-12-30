//! Store one complete sample set per video, with a shared FIFO JPEG budget.
use crate::store::{self, Writer, identity, stamp};
use anyhow::{Context, Result, ensure};
use origin_media::sampling::{self, Mode};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};
use std::path::Path;

#[derive(Debug, Default, Serialize)]
pub struct Summary {
    pub sampled: usize,
    /// Subset of sampled videos copied without invoking the decoder.
    pub reused: usize,
    pub skipped: usize,
    pub failed: usize,
    pub decoded: u64,
    pub selected: u64,
    pub cache_bytes: u64,
}

struct Video {
    id: i64,
    relative: String,
    digest: String,
    bytes: u64,
    modified: String,
    current: bool,
}

// Evict only JPEG payloads. Keep timestamps and hashes for retrieval even
// after their thumbnails have aged out. IDs define insertion order.
fn trim(db: &Connection, mut bytes: u64, budget: u64) -> Result<u64> {
    if bytes > budget {
        let mut oldest = db.prepare(
            "SELECT id,length(jpeg) FROM samples WHERE jpeg IS NOT NULL ORDER BY id LIMIT 1",
        )?;
        let mut evict = db.prepare("UPDATE samples SET jpeg=NULL WHERE id=?1")?;
        while bytes > budget {
            let (id, n): (i64, u64) = oldest.query_row([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            evict.execute([id])?;
            bytes -= n;
        }
    }
    Ok(bytes)
}

// Materialize a separate sample set so eviction and deletion remain per asset.
// Do not borrow incomplete previews when the caller requested a JPEG cache.
fn stage_copy(
    db: &Connection,
    video: &Video,
    policy: &str,
    budget: u64,
) -> Result<Option<(u64, u64, u64)>> {
    let source = db
        .prepare_cached(
            "SELECT a.id,r.decoded FROM assets a
         CROSS JOIN sample_runs r ON r.asset_id=a.id AND r.policy=?2 AND r.digest=?1
         WHERE a.state='ready' AND a.sha256=?1 AND a.id<>?3
         AND (?4 OR NOT EXISTS(SELECT 1 FROM samples s WHERE s.asset_id=a.id AND s.jpeg IS NULL))
         LIMIT 1",
        )?
        .query_row(params![video.digest, policy, video.id, budget == 0], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, u64>(1)?))
        })
        .optional()?;
    let Some((id, decoded)) = source else {
        return Ok(None);
    };
    db.execute("DELETE FROM staging", [])?;
    let selected = db
        .prepare_cached(
            "INSERT INTO staging SELECT pts_us,reason,dhash,CASE WHEN ?2 THEN jpeg END
         FROM samples WHERE asset_id=?1",
        )?
        .execute(params![id, budget > 0])?;
    if selected == 0 {
        return Ok(None);
    }
    let bytes = db.query_row(
        "SELECT coalesce(sum(length(jpeg)),0) FROM staging",
        [],
        |r| r.get(0),
    )?;
    Ok(Some((decoded, selected as u64, bytes)))
}

fn decode(
    db: &Connection,
    path: &Path,
    mode: Mode,
    budget: u64,
    stop: &crate::Stop,
) -> Result<(u64, u64, u64)> {
    db.execute("DELETE FROM staging", [])?;
    let mut count = 0;
    let mut bytes = 0;
    let mut insert = db.prepare("INSERT INTO staging VALUES(?1,?2,?3,?4)")?;
    let decoded = sampling::sample(path, mode, |sample| {
        stop.check()?;
        // Bound the temporary set too. When the cache is full, retain the
        // newest previews from this clip instead of buffering a whole movie.
        let len = sample.jpeg.len() as u64;
        let image = (len <= budget).then_some(sample.jpeg);
        if image.is_some() {
            bytes += len;
        }
        insert.execute(params![
            sample.pts_us,
            sample.reason,
            format!("{:016x}", sample.dhash),
            image
        ])?;
        while bytes > budget {
            let (pts, n): (u64, u64) = db.prepare_cached(
                "SELECT pts_us,length(jpeg) FROM staging WHERE jpeg IS NOT NULL ORDER BY pts_us LIMIT 1")?
                .query_row([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            db.prepare_cached("UPDATE staging SET jpeg=NULL WHERE pts_us=?1")?
                .execute([pts])?;
            bytes -= n;
        }
        count += 1;
        Ok(())
    })?;
    Ok((decoded, count, bytes))
}

/// Sample only ready videos under a previously indexed root. Unchanged
/// completed videos are resumable checkpoints, including across process exit.
pub fn run(
    root: &Path,
    catalog: &Path,
    mode: Mode,
    budget: u64,
    refresh: bool,
    failure: impl FnMut(&Path, &anyhow::Error),
) -> Result<Summary> {
    run_selected(
        root,
        catalog,
        Options {
            mode,
            budget,
            refresh,
            asset_id: None,
        },
        failure,
        |_, _| {},
    )
}

pub struct Options {
    pub mode: Mode,
    pub budget: u64,
    pub refresh: bool,
    pub asset_id: Option<i64>,
}

pub fn run_selected(
    root: &Path,
    catalog: &Path,
    options: Options,
    failure: impl FnMut(&Path, &anyhow::Error),
    progress: impl FnMut(usize, usize),
) -> Result<Summary> {
    run_until(
        root,
        catalog,
        options,
        &crate::Stop::default(),
        failure,
        progress,
    )
}

pub fn run_until(
    root: &Path,
    catalog: &Path,
    options: Options,
    stop: &crate::Stop,
    mut failure: impl FnMut(&Path, &anyhow::Error),
    mut progress: impl FnMut(usize, usize),
) -> Result<Summary> {
    let Options {
        mode,
        budget,
        refresh,
        asset_id,
    } = options;
    ensure!(catalog.is_file(), "run index before sample");
    let root = root.canonicalize()?;
    let key = identity(&root)?;
    let mut writer = Writer::open(catalog)?;
    let db = &mut writer.db;
    let id: i64 = db
        .query_row(
            "SELECT id FROM roots WHERE path=?1 AND identity=?2",
            params![root.to_str().context("invalid root path")?, key],
            |r| r.get(0),
        )
        .optional()?
        .context("index this folder first or reconnect the original drive")?;
    let policy = match mode {
        Mode::Fixed(n) => {
            ensure!(n > 0, "interval must be positive");
            format!("fixed-v1-{n}")
        }
        Mode::Adaptive => "adaptive-v2".into(),
    };
    let videos: usize = db.query_row(
        "SELECT count(*) FROM assets WHERE root_id=?1 AND (?2 IS NULL OR id=?2)
         AND state='ready' AND json_extract(metadata,'$.kind')='video'",
        params![id, asset_id],
        |r| r.get(0),
    )?;
    if let Some(asset) = asset_id {
        ensure!(
            videos == 1,
            "asset {asset} is not an indexed video in this folder"
        );
    }
    db.execute_batch(
        "CREATE TEMP TABLE staging(pts_us INTEGER PRIMARY KEY,reason TEXT,dhash TEXT,jpeg BLOB);
        CREATE INDEX temp.stage_images ON staging(pts_us) WHERE jpeg IS NOT NULL;",
    )?;
    let mut stats = Summary::default();
    let tx = db.transaction()?;
    let total = tx.query_row(
        "SELECT coalesce(sum(length(jpeg)),0) FROM samples WHERE jpeg IS NOT NULL",
        [],
        |r| r.get(0),
    )?;
    stats.cache_bytes = trim(&tx, total, budget)?;
    tx.commit()?;
    let mut cursor = 0;
    loop {
        progress(stats.sampled + stats.skipped + stats.failed, videos);
        stop.check()?;
        let next = db
            .prepare_cached(
                "SELECT a.id,a.relative_path,a.sha256,a.bytes,a.modified_ns,
                    coalesce(s.digest=a.sha256 AND s.policy=?3,0)
             FROM assets a LEFT JOIN sample_runs s ON s.asset_id=a.id
             WHERE a.root_id=?1 AND a.state='ready' AND a.id>?2 AND (?4 IS NULL OR a.id=?4)
               AND json_extract(a.metadata,'$.kind')='video'
             ORDER BY a.id LIMIT 1",
            )?
            .query_row(params![id, cursor, policy, asset_id], |r| {
                Ok(Video {
                    id: r.get(0)?,
                    relative: r.get(1)?,
                    digest: r.get(2)?,
                    bytes: r.get(3)?,
                    modified: r.get(4)?,
                    current: r.get(5)?,
                })
            })
            .optional()?;
        let Some(video) = next else { break };
        cursor = video.id;
        let path = root.join(&video.relative);
        let unchanged = || -> Result<()> {
            ensure!(identity(&root)? == key, "different source root");
            let (bytes, modified) = stamp(&path)?;
            ensure!(
                bytes == video.bytes && modified == video.modified,
                "source changed, run index again"
            );
            Ok(())
        };
        let result = (|| -> Result<_> {
            unchanged()?;
            if !refresh && video.current {
                return Ok(None);
            }
            let copy = if refresh {
                None
            } else {
                stage_copy(db, &video, &policy, budget)?
            };
            let set = match copy {
                Some(set) => set,
                None => decode(db, &path, mode, budget, stop)?,
            };
            unchanged()?;
            Ok(Some((set, copy.is_some())))
        })();
        stop.check()?;
        let ((decoded, selected, added), reused) = match result {
            Ok(Some(set)) => set,
            Ok(None) => {
                stats.skipped += 1;
                continue;
            }
            Err(e) => {
                stats.failed += 1;
                failure(&path, &e);
                continue;
            }
        };
        // No reader can observe a partially decoded clip. Failures leave the
        // prior completed policy in place, and the next run retries this clip.
        let tx = db.transaction()?;
        let removed: u64 = tx.query_row(
            "SELECT coalesce(sum(length(jpeg)),0) FROM samples WHERE asset_id=?1",
            [video.id],
            |r| r.get(0),
        )?;
        tx.execute("DELETE FROM sample_runs WHERE asset_id=?1", [video.id])?;
        tx.execute(
            "INSERT INTO sample_runs VALUES(?1,?2,?3,?4)",
            params![video.id, video.digest, policy, decoded],
        )?;
        tx.execute(
            "INSERT INTO samples(asset_id,pts_us,reason,dhash,jpeg)
                    SELECT ?1,pts_us,reason,dhash,jpeg FROM staging ORDER BY pts_us",
            [video.id],
        )?;
        stats.cache_bytes = trim(&tx, stats.cache_bytes - removed + added, budget)?;
        tx.commit()?;
        stats.sampled += 1;
        stats.selected += selected;
        if reused {
            stats.reused += 1;
        } else {
            stats.decoded += decoded;
        }
    }
    Ok(stats)
}

pub fn list(
    catalog: &Path,
    asset: Option<i64>,
    mut emit: impl FnMut(Value) -> Result<()>,
) -> Result<()> {
    let db = store::reader(catalog)?;
    let mut query = db.prepare(
        "SELECT f.id,f.asset_id,a.relative_path,a.root_id,f.pts_us,f.reason,f.dhash,
                coalesce(length(f.jpeg),0),s.policy
         FROM samples f JOIN sample_runs s ON s.asset_id=f.asset_id
         JOIN assets a ON a.id=s.asset_id AND s.digest=a.sha256
         WHERE a.state='ready' AND (?1 IS NULL OR a.id=?1)
         ORDER BY f.asset_id,f.pts_us",
    )?;
    let mut rows = query.query([asset])?;
    while let Some(r) = rows.next()? {
        let us: u64 = r.get(4)?;
        emit(
            json!({"sample_id":r.get::<_,i64>(0)?,"asset_id":r.get::<_,i64>(1)?,
            "relative_path":r.get::<_,String>(2)?,"root_id":r.get::<_,i64>(3)?,
            "pts_us":us,"at_ms":(us+500)/1000,"reason":r.get::<_,String>(5)?,
            "dhash":r.get::<_,String>(6)?,"thumbnail_bytes":r.get::<_,u64>(7)?,
            "policy":r.get::<_,String>(8)?}),
        )?;
    }
    Ok(())
}

pub fn thumbnail(catalog: &Path, id: i64) -> Result<Vec<u8>> {
    let db = store::reader(catalog)?;
    db.query_row(
        "SELECT f.jpeg FROM samples f JOIN assets a ON f.asset_id=a.id
        WHERE f.id=?1 AND a.state='ready' AND f.jpeg IS NOT NULL",
        [id],
        |r| r.get(0),
    )
    .optional()?
    .context("sample not cached; run sample --refresh with a larger budget")
}

/// A small, read-only contact sheet. No access to the media drive is needed.
/// Match both the durable ID and location before serving cached pixels.
pub fn storyboard(
    catalog: &Path,
    asset: i64,
    path: &Path,
    limit: usize,
) -> Result<Vec<(u64, Vec<u8>)>> {
    ensure!((2..=24).contains(&limit), "invalid storyboard size");
    let mut db = store::reader(catalog)?;
    let tx = db.transaction()?;
    if !tx.table_exists(None, "samples")? {
        return Ok(Vec::new());
    }
    let location = tx
        .query_row(
            "SELECT r.path,a.relative_path FROM assets a JOIN roots r ON a.root_id=r.id
         JOIN sample_runs s ON s.asset_id=a.id AND s.digest=a.sha256
         WHERE a.id=?1 AND a.state='ready'",
            [asset],
            |row| {
                Ok(std::path::PathBuf::from(row.get::<_, String>(0)?)
                    .join(row.get::<_, String>(1)?))
            },
        )
        .optional()?;
    if location.as_deref() != Some(path) {
        return Ok(Vec::new());
    }
    // Seek within the existing (asset_id,pts_us) index. An evicted prefix
    // should only be traversed once, even for a very long recording.
    let range:Option<(u64,u64)>=tx.query_row(
        "SELECT pts_us,(SELECT pts_us FROM samples WHERE asset_id=?1 AND jpeg IS NOT NULL ORDER BY pts_us DESC LIMIT 1)
         FROM samples WHERE asset_id=?1 AND jpeg IS NOT NULL ORDER BY pts_us LIMIT 1",
        [asset],|row|Ok((row.get(0)?,row.get(1)?))
    ).optional()?;
    let Some((first, last)) = range else {
        return Ok(Vec::new());
    };
    let mut seek = tx.prepare(
        "SELECT pts_us,jpeg FROM samples WHERE asset_id=?1 AND pts_us>=?2 AND jpeg IS NOT NULL
         ORDER BY pts_us LIMIT 1",
    )?;
    let mut frames = Vec::new();
    let mut previous = None;
    for step in 0..limit {
        let target = first + ((last - first) as u128 * step as u128 / (limit - 1) as u128) as u64;
        if previous.is_some_and(|t| t >= target) {
            continue;
        }
        let (us, jpeg): (u64, Vec<u8>) =
            seek.query_row(params![asset, target], |row| Ok((row.get(0)?, row.get(1)?)))?;
        previous = Some(us);
        frames.push(((us + 500) / 1000, jpeg));
    }
    Ok(frames)
}
