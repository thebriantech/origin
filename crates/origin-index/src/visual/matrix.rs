//! Blocked exhaustive search. Each lane is an independent dot product in
//! database order, so vectorization does not reorder floating-point sums.
use super::*;
use crate::snapshot::Cache;
use rayon::prelude::*;
use std::sync::OnceLock;

const LANES: usize = 32;
static CACHE: Cache<Matrix> = Cache::new();
static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();

#[cfg(windows)]
fn memory() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut s = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the caller owns a valid structure with its size initialized.
    (unsafe { GlobalMemoryStatusEx(&mut s) } != 0).then_some((s.ullTotalPhys, s.ullAvailPhys))
}
#[cfg(target_os = "linux")]
fn memory() -> Option<(u64, u64)> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let read = |prefix: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(prefix))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()?
            .checked_mul(1024)
    };
    let mut total = read("MemTotal:")?;
    let mut free = read("MemAvailable:")?;
    let cgroup = |s: &str| std::fs::read_to_string(s).ok()?.trim().parse::<u64>().ok();
    if let (Some(max), Some(used)) = (
        cgroup("/sys/fs/cgroup/memory.max"),
        cgroup("/sys/fs/cgroup/memory.current"),
    ) {
        total = total.min(max);
        free = free.min(max.saturating_sub(used));
    }
    Some((total, free))
}
#[cfg(not(any(windows, target_os = "linux")))]
fn memory() -> Option<(u64, u64)> {
    None
}

fn budget() -> u64 {
    let (total, free) = memory().unwrap_or((2 << 30, 1 << 30));
    let requested = std::env::var("ORIGIN_VECTOR_CACHE_MIB")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .map(|v| v.saturating_mul(1 << 20))
        .unwrap_or((total / 8).min(4 << 30));
    requested.min(free / 3)
}

#[derive(Clone, Copy, Debug)]
struct Key {
    asset: i64,
    sample: Option<i64>,
}
struct Matrix {
    keys: Vec<Key>,
    data: Vec<[f32; LANES]>,
    dim: usize,
}
impl Matrix {
    fn load(db: &Connection, model: &str, dim: usize, cap: u64) -> Result<Option<Self>> {
        let count: usize = db.query_row(
            "SELECT count(*) FROM visual_vectors WHERE model=?1",
            [model],
            |r| r.get(0),
        )?;
        let blocks = count.div_ceil(LANES);
        let Some(rows) = blocks.checked_mul(dim) else {
            return Ok(None);
        };
        let need = rows
            .saturating_mul(size_of::<[f32; LANES]>())
            .saturating_add(count.saturating_mul(size_of::<Key>() + 4));
        if need as u64 > cap || count == 0 {
            return Ok(None);
        }
        let mut matrix = Self {
            keys: Vec::new(),
            data: Vec::new(),
            dim,
        };
        if matrix.keys.try_reserve_exact(count).is_err()
            || matrix.data.try_reserve_exact(rows).is_err()
        {
            return Ok(None);
        }
        let mut stmt = db.prepare(
            "SELECT v.asset_id,v.sample_id,v.vector FROM visual_vectors v
            JOIN assets a ON a.id=v.asset_id AND a.sha256=v.digest
            WHERE v.model=?1 AND a.state='ready' ORDER BY v.asset_id,ifnull(v.sample_id,0)",
        )?;
        let mut rows = stmt.query([model])?;
        // Stage a whole block in L2, then append sequentially to the matrix.
        let mut block = vec![[0f32; LANES]; dim];
        while let Some(row) = rows.next()? {
            let bytes = row.get_ref(2)?.as_blob()?;
            ensure!(bytes.len() == dim * 4, "wrong vector dimension");
            let lane = matrix.keys.len() % LANES;
            for (dst, src) in block.iter_mut().zip(bytes.as_chunks::<4>().0) {
                dst[lane] = f32::from_le_bytes(*src);
            }
            if lane + 1 == LANES {
                matrix.data.extend_from_slice(&block);
            }
            matrix.keys.push(Key {
                asset: row.get(0)?,
                sample: row.get(1)?,
            });
        }
        if !matrix.keys.len().is_multiple_of(LANES) {
            matrix.data.extend_from_slice(&block);
        }
        Ok(Some(matrix))
    }

    fn best(&self, query: &[f32], limit: usize) -> Result<Vec<(f32, Key)>> {
        ensure!(query.len() == self.dim, "wrong vector dimension");
        let dot = |block: &[[f32; LANES]]| {
            let mut sum = [0f32; LANES];
            for (row, &q) in block.iter().zip(query) {
                for j in 0..LANES {
                    sum[j] += row[j] * q;
                }
            }
            sum
        };
        let pool = POOL.get_or_init(|| {
            let threads = std::thread::available_parallelism()
                .map_or(1, usize::from)
                .min(6);
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .ok()
        });
        let scores: Vec<_> = if let Some(pool) = pool
            && self.keys.len() >= 2048
        {
            pool.install(|| self.data.par_chunks_exact(self.dim).map(dot).collect())
        } else {
            self.data.chunks_exact(self.dim).map(dot).collect()
        };
        let mut top = Vec::<(f32, Key)>::with_capacity(limit + 1);
        let mut i = 0;
        while i < self.keys.len() {
            let mut key = self.keys[i];
            let mut best = f32::NEG_INFINITY;
            while i < self.keys.len() && self.keys[i].asset == key.asset {
                let score = scores[i / LANES][i % LANES];
                ensure!(score.is_finite(), "invalid vector");
                if score > best {
                    key = self.keys[i];
                    best = score;
                }
                i += 1;
            }
            if top.len() == limit && top[limit - 1].0 >= best {
                continue;
            }
            let at = top.partition_point(|x| x.0 >= best);
            top.insert(at, (best, key));
            top.truncate(limit);
        }
        Ok(top)
    }
    fn hits(&self, db: &Connection, query: &[f32], limit: usize) -> Result<Vec<Hit>> {
        let mut hydrate=db.prepare("SELECT a.root_id,r.path,a.relative_path,
            CASE WHEN ?2 IS NULL AND json_extract(a.metadata,'$.kind')='video' THEN 0 ELSE s.pts_us END
            FROM assets a JOIN roots r ON r.id=a.root_id LEFT JOIN samples s ON s.id=?2
            WHERE a.id=?1 AND a.state='ready'")?;
        self.best(query, limit)?
            .into_iter()
            .map(|(score, k)| {
                Ok(hydrate.query_row(params![k.asset, k.sample], |row| {
                    let pts_us: Option<u64> = row.get(3)?;
                    Ok(Hit {
                        asset_id: k.asset,
                        root_id: row.get(0)?,
                        sample_id: k.sample,
                        score,
                        pts_us,
                        at_ms: pts_us.map(|us| (us + 500) / 1000),
                        refinement: None,
                        path: Path::new(&row.get::<_, String>(1)?).join(row.get::<_, String>(2)?),
                    })
                })?)
            })
            .collect()
    }
}

pub(super) fn ranked(
    path: &Path,
    model: &str,
    q: &[f32],
    k: usize,
) -> Result<(Connection, Vec<Hit>)> {
    check(q)?;
    ensure!((1..=100).contains(&k), "limit must be between 1 and 100");
    let (db, cache) = CACHE.get(path, model, |db| Matrix::load(db, model, q.len(), budget()))?;
    let hits = match cache {
        Some(index) => index.hits(&db, q, k)?,
        None => rank(&db, model, q, k)?,
    };
    Ok((db, hits))
}

#[test]
fn identical_to_streaming_with_ties_and_partial_blocks() -> Result<()> {
    let db = Connection::open_in_memory()?;
    db.execute_batch(include_str!("../schema.sql"))?;
    db.execute_batch(include_str!("../samples.sql"))?;
    db.execute_batch(include_str!("../visual.sql"))?;
    db.execute("INSERT INTO roots VALUES(1,'root','id')", [])?;
    for id in 1..=2133 {
        db.execute(
            "INSERT INTO assets VALUES(?1,1,?2,1,'0','ready','digest','{}',NULL)",
            params![id, id.to_string()],
        )?;
        let values: Vec<u8> = (0..43)
            .map(|j| (((id * 17 + j * 13) % 67) as f32 - 33.) / 125.)
            .flat_map(f32::to_le_bytes)
            .collect();
        db.execute(
            "INSERT INTO visual_vectors VALUES(?1,NULL,'digest','v',?2)",
            params![id, values],
        )?;
    }
    assert!(Matrix::load(&db, "v", 43, 0)?.is_none());
    let m = Matrix::load(&db, "v", 43, u64::MAX)?.unwrap();
    let query = vec![1. / 43f32.sqrt(); 43];
    for k in [1, 12, 100] {
        let a = rank(&db, "v", &query, k)?;
        let b = m.hits(&db, &query, k)?;
        assert_eq!(serde_json::to_value(a)?, serde_json::to_value(b)?);
    }
    Ok(())
}
