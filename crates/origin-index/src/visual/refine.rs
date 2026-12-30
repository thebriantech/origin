use super::{Hit, rank};
use crate::store::{self, identity, stamp};
use anyhow::{Result, ensure};
use origin_media::matching::{Evidence, Reference};
use serde::Serialize;
use std::path::{Path, PathBuf};

const SHORTLIST: usize = 6;

#[derive(Debug, Serialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Refined,
    Ambiguous,
    Inconclusive,
    Unavailable,
    NotChecked,
}

#[derive(Debug, Serialize)]
pub struct Review {
    pub status: Status,
    pub initial_rank: usize,
    pub initial_sample_id: Option<i64>,
    pub initial_pts_us: Option<u64>,
    pub evidence: Option<Evidence>,
}

struct Source {
    root: PathBuf,
    key: String,
    bytes: u64,
    modified: String,
}

impl Source {
    fn check(&self, path: &Path) -> Result<()> {
        ensure!(
            identity(&self.root)? == self.key,
            "source offline or replaced"
        );
        ensure!(
            path.canonicalize()?.starts_with(&self.root),
            "source outside root"
        );
        let (bytes, modified) = stamp(path)?;
        ensure!(
            bytes == self.bytes && modified == self.modified,
            "source changed"
        );
        Ok(())
    }

    fn inspect(&self, hit: &Hit, reference: &Reference) -> Result<Option<Evidence>> {
        self.check(&hit.path)?;
        let result = reference.inspect(&hit.path, hit.pts_us)?;
        self.check(&hit.path)?;
        Ok(result)
    }
}

/// Rerank a fixed shortlist independently of the display limit. The original
/// cosine score stays available even when local geometry changes the order.
pub fn search_refined(
    catalog: &Path,
    model: &str,
    query: &[f32],
    limit: usize,
    image: &Path,
) -> Result<Vec<Hit>> {
    ensure!(
        (1..=100).contains(&limit),
        "limit must be between 1 and 100"
    );
    let reference = Reference::open(image)?;
    // Read ranks and file stamps from a single snapshot, then release the
    // catalog before doing potentially slow I/O on removable storage.
    let (mut hits, sources) = {
        let mut db = store::reader(catalog)?;
        let tx = db.transaction()?;
        let hits = rank(&tx, model, query, limit.max(SHORTLIST))?;
        let mut stmt = tx.prepare(
            "SELECT r.path,r.identity,a.bytes,a.modified_ns
            FROM assets a JOIN roots r ON a.root_id=r.id WHERE a.id=?1",
        )?;
        let sources = hits
            .iter()
            .take(SHORTLIST)
            .map(|h| {
                stmt.query_row([h.asset_id], |row| {
                    Ok(Source {
                        root: PathBuf::from(row.get::<_, String>(0)?),
                        key: row.get(1)?,
                        bytes: row.get(2)?,
                        modified: row.get(3)?,
                    })
                })
            })
            .collect::<rusqlite::Result<Vec<_>>>()?;
        (hits, sources)
    };

    for (index, hit) in hits.iter_mut().enumerate() {
        let mut review = Review {
            status: Status::NotChecked,
            initial_rank: index + 1,
            initial_sample_id: hit.sample_id,
            initial_pts_us: hit.pts_us,
            evidence: None,
        };
        if let Some(source) = sources.get(index) {
            review.status = Status::Inconclusive;
            if reference.textured() {
                match source.inspect(hit, &reference) {
                    Ok(Some(e)) => {
                        if e.supported() {
                            review.status = if e.time_ambiguous {
                                Status::Ambiguous
                            } else {
                                Status::Refined
                            };
                            if let Some(us) = e.pts_us
                                && Some(us) != hit.pts_us
                            {
                                // The refined frame has no corresponding cached JPEG.
                                hit.sample_id = None;
                                hit.pts_us = Some(us);
                                hit.at_ms = Some((us + 500) / 1000);
                            }
                        }
                        review.evidence = Some(e);
                    }
                    Ok(None) => (),
                    Err(_) => review.status = Status::Unavailable,
                }
            }
        }
        hit.refinement = Some(review);
    }

    let cost = |h: &Hit| {
        h.refinement
            .as_ref()
            .and_then(|r| r.evidence.as_ref())
            .filter(|e| e.supported())
            .map_or(f32::INFINITY, |e| e.error)
    };
    // Stable sort retains the visual ranking for all unconfirmed candidates.
    hits.sort_by(|a, b| cost(a).total_cmp(&cost(b)));
    if let Some(best) = hits.first().map(cost).filter(|v| v.is_finite()) {
        let close = hits.partition_point(|h| cost(h) <= best + 1.);
        if close > 1 {
            for h in &mut hits[..close] {
                if let Some(r) = &mut h.refinement {
                    r.status = Status::Ambiguous;
                }
            }
        }
    }
    hits.truncate(limit);
    Ok(hits)
}
