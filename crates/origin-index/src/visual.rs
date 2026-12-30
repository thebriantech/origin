//! Incremental visual index. The encoder and its model files live outside the catalog.
mod matrix;
mod refine;
use crate::store::{self, Writer, identity, stamp};
use anyhow::{Result, ensure};
use origin_media::sampling::{self, Mode};
pub use refine::{Review, Status, search_refined};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::path::{Path, PathBuf};

pub enum Input<'a> {
    Image(&'a Path),
    Preview(&'a [u8]),
}

#[derive(Default, Serialize)]
pub struct Summary {
    pub encoded: usize,
    pub reused: usize,
    pub skipped: usize,
    pub unsampled_videos: usize,
    pub failed_assets: usize,
}

pub(crate) fn check(v: &[f32]) -> Result<()> {
    let norm = v.iter().map(|x| x * x).sum::<f32>();
    ensure!((norm - 1.).abs() < 0.001, "expected a finite unit vector");
    Ok(())
}

struct Asset {
    id: i64,
    root: PathBuf,
    key: String,
    path: PathBuf,
    bytes: u64,
    modified: String,
    digest: String,
    video: bool,
    policy: Option<String>,
}

impl Asset {
    fn unchanged(&self) -> Result<()> {
        ensure!(identity(&self.root)? == self.key, "different source root");
        let (size, time) = stamp(&self.path)?;
        ensure!(
            size == self.bytes && time == self.modified,
            "source changed, run index again"
        );
        Ok(())
    }

    fn process(
        &self,
        db: &Connection,
        model: &str,
        encode: &mut impl FnMut(Input) -> Result<Vec<f32>>,
        stats: &mut Summary,
        stop: &crate::Stop,
    ) -> Result<()> {
        let mut exists = db.prepare_cached(
            "SELECT 1 FROM visual_vectors WHERE model=?1 AND asset_id=?2 AND ifnull(sample_id,0)=?3")?;
        let mut cached = |id: i64| -> Result<bool> {
            let found = exists.exists(params![model, self.id, id])?;
            stats.skipped += usize::from(found);
            Ok(found)
        };
        // Keep the poster searchable until the first scene vector has committed.
        let mut insert = db.prepare_cached("INSERT INTO visual_vectors(asset_id,sample_id,digest,model,vector) VALUES(?1,?2,?3,?4,?5)")?;
        let mut retire_cover = self.video && self.policy.is_some();
        // Restrict reuse to ready sources with identical bytes and the same encoder.
        // Keep separate rows so removal or resampling of one copy cannot affect another.
        let copy_overview = || -> Result<bool> {
            Ok(db
                .prepare_cached(
                    "INSERT INTO visual_vectors(asset_id,sample_id,digest,model,vector)
                SELECT ?1,NULL,?2,?3,v.vector FROM assets a
                CROSS JOIN visual_vectors v ON v.asset_id=a.id AND v.model=?3
                    AND ifnull(v.sample_id,0)=0 AND v.digest=?2
                WHERE a.state='ready' AND a.sha256=?2 AND a.id<>?1
                    AND json_extract(a.metadata,'$.kind')=?4 LIMIT 1",
                )?
                .execute(params![
                    self.id,
                    self.digest,
                    model,
                    if self.video { "video" } else { "image" }
                ])?
                == 1)
        };
        let mut save = |sample: Option<i64>, v: Option<Vec<f32>>| -> Result<()> {
            if let Some(v) = v {
                check(&v)?;
                let blob: Vec<u8> = v.into_iter().flat_map(f32::to_le_bytes).collect();
                insert.execute(params![self.id, sample, self.digest, model, blob])?;
                stats.encoded += 1;
            } else {
                stats.reused += 1;
            }
            if retire_cover {
                retire_cover = false;
                db.prepare_cached("DELETE FROM visual_vectors WHERE asset_id=?1 AND model=?2 AND sample_id IS NULL")?
                    .execute(params![self.id,model])?;
            }
            Ok(())
        };
        if !self.video {
            if !cached(0)? {
                self.unchanged()?;
                if copy_overview()? {
                    return save(None, None);
                }
                let v = encode(Input::Image(&self.path))?;
                self.unchanged()?;
                save(None, Some(v))?;
            }
            return Ok(());
        }
        if self.policy.is_none() {
            stats.unsampled_videos += 1;
            if !cached(0)? && db.table_exists(None, "posters")? {
                if copy_overview()? {
                    return save(None, None);
                }
                let cover: Option<Vec<u8>> = db
                    .prepare_cached("SELECT png FROM posters WHERE asset_id=?1 AND digest=?2")?
                    .query_row(params![self.id, self.digest], |r| r.get(0))
                    .optional()?;
                if let Some(bytes) = cover {
                    save(None, Some(encode(Input::Preview(&bytes))?))?;
                }
            }
            return Ok(());
        }
        // Store one vector at a time. Cached frames work even with the drive offline.
        let mut frames = db.prepare_cached(
            "SELECT id,pts_us,dhash FROM samples WHERE asset_id=?1 ORDER BY pts_us",
        )?;
        let mut rows = frames.query([self.id])?;
        let mut preview = db.prepare_cached("SELECT jpeg FROM samples WHERE id=?1")?;
        let mut copy_scene = db.prepare_cached(
            "INSERT INTO visual_vectors(asset_id,sample_id,digest,model,vector)
            SELECT ?1,?2,?3,?4,v.vector FROM assets a
            CROSS JOIN sample_runs r ON r.asset_id=a.id AND r.digest=?3 AND r.policy=?5
            CROSS JOIN samples s ON s.asset_id=a.id AND s.pts_us=?6 AND s.dhash=?7
            CROSS JOIN visual_vectors v ON v.asset_id=a.id AND v.model=?4
                AND ifnull(v.sample_id,0)=s.id AND v.digest=?3
            WHERE a.state='ready' AND a.sha256=?3 AND a.id<>?1 LIMIT 1",
        )?;
        let mut missing = 0usize;
        while let Some(row) = rows.next()? {
            stop.check()?;
            let id = row.get(0)?;
            if cached(id)? {
                continue;
            }
            if copy_scene.execute(params![
                self.id,
                id,
                self.digest,
                model,
                self.policy,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?
            ])? == 1
            {
                save(Some(id), None)?;
                continue;
            }
            let jpeg: Option<Vec<u8>> = preview.query_row([id], |r| r.get(0))?;
            match jpeg.as_deref() {
                Some(jpeg) => save(Some(id), Some(encode(Input::Preview(jpeg))?))?,
                None => missing += 1,
            }
        }
        if missing == 0 {
            return Ok(());
        }
        // Replay once for evicted previews. Never attach a different frame to a stored timestamp.
        self.unchanged()?;
        let mode = match self.policy.as_deref() {
            Some("adaptive-v2") => Mode::Adaptive,
            Some(s) if s.starts_with("fixed-v1-") => Mode::Fixed(s["fixed-v1-".len()..].parse()?),
            _ => anyhow::bail!("unknown sampling policy, run sample --refresh"),
        };
        let mut lookup = db.prepare_cached(
            "SELECT s.id FROM samples s WHERE s.asset_id=?1 AND s.pts_us=?2 AND s.dhash=?3 AND s.jpeg IS NULL
             AND NOT EXISTS(SELECT 1 FROM visual_vectors WHERE model=?4 AND asset_id=?1 AND ifnull(sample_id,0)=s.id)")?;
        sampling::sample(&self.path, mode, |frame| {
            stop.check()?;
            let id = lookup
                .query_row(
                    params![
                        self.id,
                        frame.pts_us,
                        format!("{:016x}", frame.dhash),
                        model
                    ],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(id) = id {
                let v = encode(Input::Preview(&frame.jpeg))?;
                self.unchanged()?;
                save(Some(id), Some(v))?;
                missing -= 1;
            }
            Ok(())
        })?;
        ensure!(
            missing == 0,
            "{missing} samples did not match, run index and sample --refresh"
        );
        Ok(())
    }
}

pub fn embed(
    catalog: &Path,
    model: &str,
    encode: impl FnMut(Input) -> Result<Vec<f32>>,
    failure: impl FnMut(&Path, &anyhow::Error),
) -> Result<Summary> {
    embed_with_progress(catalog, model, encode, failure, |_, _| {})
}

/// Report completed source files, including cached, failed and unsampled assets.
pub fn embed_with_progress(
    catalog: &Path,
    model: &str,
    encode: impl FnMut(Input) -> Result<Vec<f32>>,
    failure: impl FnMut(&Path, &anyhow::Error),
    progress: impl FnMut(usize, usize),
) -> Result<Summary> {
    embed_until(
        catalog,
        model,
        None,
        &crate::Stop::default(),
        encode,
        failure,
        progress,
    )
}

pub fn embed_until(
    catalog: &Path,
    model: &str,
    root: Option<&Path>,
    stop: &crate::Stop,
    mut encode: impl FnMut(Input) -> Result<Vec<f32>>,
    mut failure: impl FnMut(&Path, &anyhow::Error),
    mut progress: impl FnMut(usize, usize),
) -> Result<Summary> {
    ensure!(catalog.is_file(), "run index before embed");
    let writer = Writer::open(catalog)?;
    let db = &writer.db;
    let mut stats = Summary::default();
    let root_id: Option<i64> = root
        .map(|path| -> Result<i64> {
            let path = path.canonicalize()?;
            Ok(db.query_row(
                "SELECT id FROM roots WHERE path=?1 AND identity=?2",
                params![path.to_str(), identity(&path)?],
                |r| r.get(0),
            )?)
        })
        .transpose()?;
    let total = db.query_row(
        "SELECT count(*) FROM assets WHERE state='ready' AND (?1 IS NULL OR root_id=?1)
        AND json_extract(metadata,'$.kind') IN ('image','video')",
        [root_id],
        |r| r.get(0),
    )?;
    let mut done = 0;
    progress(done, total);
    let mut next=db.prepare(
        "SELECT a.id,r.path,r.identity,a.relative_path,a.bytes,a.modified_ns,a.sha256,
                json_extract(a.metadata,'$.kind')='video',s.policy
         FROM assets a JOIN roots r ON r.id=a.root_id LEFT JOIN sample_runs s ON s.asset_id=a.id AND s.digest=a.sha256
         WHERE a.state='ready' AND a.id>?1 AND (?2 IS NULL OR a.root_id=?2) AND json_extract(a.metadata,'$.kind') IN ('image','video')
         ORDER BY a.id LIMIT 1")?;
    let mut cursor = 0;
    while let Some(asset) = next
        .query_row(params![cursor, root_id], |r| {
            let root = PathBuf::from(r.get::<_, String>(1)?);
            Ok(Asset {
                id: r.get(0)?,
                path: root.join(r.get::<_, String>(3)?),
                root,
                key: r.get(2)?,
                bytes: r.get(4)?,
                modified: r.get(5)?,
                digest: r.get(6)?,
                video: r.get(7)?,
                policy: r.get(8)?,
            })
        })
        .optional()?
    {
        stop.check()?;
        cursor = asset.id;
        if let Err(e) = asset.process(db, model, &mut encode, &mut stats, stop) {
            stop.check()?;
            if e.is::<rusqlite::Error>() {
                return Err(e);
            }
            stats.failed_assets += 1;
            failure(&asset.path, &e);
        }
        done += 1;
        progress(done, total);
    }
    Ok(stats)
}

#[derive(Debug, Serialize)]
pub struct Hit {
    pub score: f32,
    pub asset_id: i64,
    pub root_id: i64,
    pub path: PathBuf,
    pub sample_id: Option<i64>,
    pub pts_us: Option<u64>,
    pub at_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refinement: Option<Review>,
}

/// Resolve a reference exclusively from already indexed vectors.
pub fn reference(catalog: &Path, model: &str, asset: i64, sample: Option<i64>) -> Result<Vec<f32>> {
    let db = store::reader(catalog)?;
    let blob: Vec<u8> = db.query_row(
        "SELECT v.vector FROM visual_vectors v JOIN assets a ON a.id=v.asset_id
        WHERE v.model=?1 AND v.asset_id=?2 AND a.state='ready' AND v.digest=a.sha256
        AND (?3 IS NULL OR v.sample_id=?3) ORDER BY ifnull(v.sample_id,0) LIMIT 1",
        params![model, asset, sample],
        |r| r.get(0),
    )?;
    let v: Vec<_> = blob
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(f32::from_le_bytes)
        .collect();
    check(&v)?;
    Ok(v)
}

/// Exact cosine ranking. Retain the best frame per asset and at most k results.
pub fn search(catalog: &Path, model: &str, query: &[f32], limit: usize) -> Result<Vec<Hit>> {
    Ok(matrix::ranked(catalog, model, query, limit)?.1)
}

fn rank(db: &Connection, model: &str, query: &[f32], limit: usize) -> Result<Vec<Hit>> {
    check(query)?;
    ensure!(
        (1..=100).contains(&limit),
        "limit must be between 1 and 100"
    );
    ensure!(
        db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? >= 3,
        "run embed before search"
    );
    let mut stmt = db.prepare(
        "SELECT v.asset_id,v.vector,v.sample_id,CASE WHEN v.sample_id IS NULL AND json_extract(a.metadata,'$.kind')='video' THEN 0 ELSE s.pts_us END,a.root_id,r.path,a.relative_path
         FROM visual_vectors v JOIN assets a ON a.id=v.asset_id AND a.sha256=v.digest
         JOIN roots r ON r.id=a.root_id LEFT JOIN samples s ON s.id=v.sample_id
         WHERE v.model=?1 AND a.state='ready' ORDER BY v.asset_id,ifnull(v.sample_id,0)",
    )?;
    let mut rows = stmt.query([model])?;
    let mut top = Vec::<Hit>::new();
    let mut best: Option<Hit> = None;
    let mut retain = |hit: Hit| {
        let at = top.partition_point(|h| h.score >= hit.score);
        if at < limit {
            top.insert(at, hit);
            top.truncate(limit);
        }
    };
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        if best.as_ref().is_some_and(|h| h.asset_id != id) {
            retain(best.take().unwrap());
        }
        let blob = row.get_ref(1)?.as_blob()?;
        ensure!(blob.len() == query.len() * 4, "wrong vector dimension");
        let score = query
            .iter()
            .zip(blob.as_chunks::<4>().0)
            .map(|(q, b)| q * f32::from_le_bytes(*b))
            .sum::<f32>();
        ensure!(score.is_finite(), "invalid vector");
        if best.as_ref().is_none_or(|h| score > h.score) {
            let pts_us: Option<u64> = row.get(3)?;
            best = Some(Hit {
                score,
                asset_id: id,
                root_id: row.get(4)?,
                path: Path::new(&row.get::<_, String>(5)?).join(row.get::<_, String>(6)?),
                sample_id: row.get(2)?,
                pts_us,
                at_ms: pts_us.map(|us| (us + 500) / 1000),
                refinement: None,
            });
        }
    }
    if let Some(hit) = best {
        retain(hit)
    }
    Ok(top)
}
