//! Consistent literal name and metadata filters for the app, CLI and agent tools.
use crate::store::Writer;
use anyhow::{Result, ensure};
use serde_json::Value;
use std::path::Path;

#[derive(Default)]
pub struct Filter {
    name: String,
    kind: Option<String>,
    ext: Option<String>,
    min_ms: Option<u64>,
    max_ms: Option<u64>,
    height: Option<u64>,
}

impl Filter {
    pub fn parse(q: &str) -> Result<Self> {
        let mut f = Self::default();
        let mut words = Vec::new();
        let lower = q.trim().to_lowercase();
        for term in lower.split_whitespace() {
            match term.split_once(':') {
                Some(("kind", v)) => {
                    ensure!(
                        matches!(v, "audio" | "image" | "video"),
                        "Use kind:audio, kind:video or kind:image"
                    );
                    f.kind = Some(v.into());
                }
                Some(("ext", v)) => f.ext = Some(format!(".{}", v.trim_start_matches('.'))),
                Some(("min", v)) => f.min_ms = Some(v.parse::<u64>()?.saturating_mul(1000)),
                Some(("max", v)) => f.max_ms = Some(v.parse::<u64>()?.saturating_mul(1000)),
                Some(("height", v)) => f.height = Some(v.parse()?),
                _ => words.push(term),
            }
        }
        f.name = words.join(" ");
        Ok(f)
    }

    pub fn matches(&self, row: &Value) -> bool {
        if row["state"] != "ready" {
            return false;
        }
        let name = row["relative_path"]
            .as_str()
            .unwrap_or_default()
            .to_lowercase();
        let meta = &row["metadata"];
        let duration = meta["duration_ms"].as_u64();
        name.contains(&self.name)
            && self.ext.as_ref().is_none_or(|ext| name.ends_with(ext))
            && self
                .kind
                .as_ref()
                .is_none_or(|kind| meta["kind"] == kind.as_str())
            && self
                .min_ms
                .is_none_or(|n| duration.is_some_and(|ms| ms >= n))
            && self
                .max_ms
                .is_none_or(|n| duration.is_some_and(|ms| ms <= n))
            && self
                .height
                .is_none_or(|n| meta["video"]["height"].as_u64().is_some_and(|h| h >= n))
    }
}

// Store the searchable projection only. Materialize JSON, full paths and previews for a single page.
struct Names {
    entries: Vec<Entry>,
    text: Vec<u8>,
}
struct Entry {
    id: i64,
    end: u32,
    kind: u8,
    duration: i64,
    height: i64,
}
static NAMES: crate::snapshot::Cache<Names> = crate::snapshot::Cache::new();

const PROJECTION:&str="SELECT id,relative_path,CASE json_extract(metadata,'$.kind') WHEN 'video' THEN 1 WHEN 'audio' THEN 2 WHEN 'image' THEN 3 ELSE 0 END,
    coalesce(json_extract(metadata,'$.duration_ms'),-1),coalesce(json_extract(metadata,'$.video.height'),-1)
    FROM assets WHERE state='ready' ORDER BY id";

fn project(r: &rusqlite::Row<'_>) -> rusqlite::Result<Entry> {
    Ok(Entry {
        id: r.get(0)?,
        end: 0,
        kind: r.get(2)?,
        duration: r.get(3)?,
        height: r.get(4)?,
    })
}

impl Names {
    fn load(db: &rusqlite::Connection) -> Result<Option<Self>> {
        let mut entries = Vec::new();
        let mut text = Vec::new();
        let mut stmt = db.prepare(PROJECTION)?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let name = r.get_ref(1)?.as_str()?.to_lowercase();
            if entries.len() >= 2_000_000 || text.len() + name.len() > 64 * 1024 * 1024 {
                return Ok(None);
            }
            text.extend_from_slice(name.as_bytes());
            entries.push(Entry {
                end: text.len() as u32,
                ..project(r)?
            });
        }
        Ok(Some(Self { entries, text }))
    }
}

impl Filter {
    /// Count matches in asset order. Return full rows only for the requested range.
    pub fn page(
        &self,
        catalog: &Path,
        asset: Option<i64>,
        offset: usize,
        limit: usize,
    ) -> Result<(usize, Vec<Value>)> {
        ensure!((1..=100).contains(&limit), "invalid page size");
        let all = self.name.is_empty()
            && self.ext.is_none()
            && self.kind.is_none()
            && self.min_ms.is_none()
            && self.max_ms.is_none()
            && self.height.is_none();
        let (db, cache) = if asset.is_some() || all {
            let db = crate::store::reader(catalog)?;
            db.execute_batch("BEGIN")?;
            (db, None)
        } else {
            NAMES.get(catalog, "names", Names::load)?
        };
        let mut ids = Vec::with_capacity(limit);
        let mut total = 0;
        if let Some(id) = asset {
            ids.push(id);
        } else if all {
            total = db.query_row("SELECT count(*) FROM assets WHERE state='ready'", [], |r| {
                r.get(0)
            })?;
            if offset < total {
                let mut stmt = db.prepare(
                    "SELECT id FROM assets WHERE state='ready' ORDER BY id LIMIT ?1 OFFSET ?2",
                )?;
                ids = stmt
                    .query_map([limit, offset], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
            }
        } else {
            let finder = memchr::memmem::Finder::new(self.name.as_bytes());
            let kind = self.kind.as_deref().map(|s| match s {
                "video" => 1,
                "audio" => 2,
                _ => 3,
            });
            let mut visit = |e: &Entry, name: &[u8]| {
                if kind.is_some_and(|k| e.kind != k)
                    || self
                        .min_ms
                        .is_some_and(|v| e.duration < 0 || (e.duration as u64) < v)
                    || self
                        .max_ms
                        .is_some_and(|v| e.duration < 0 || e.duration as u64 > v)
                    || self
                        .height
                        .is_some_and(|h| e.height < 0 || (e.height as u64) < h)
                    || self
                        .ext
                        .as_ref()
                        .is_some_and(|ext| !name.ends_with(ext.as_bytes()))
                    || finder.find(name).is_none()
                {
                    return;
                }
                if total >= offset && ids.len() < limit {
                    ids.push(e.id);
                }
                total += 1;
            };
            if let Some(names) = cache {
                let mut start = 0;
                for e in &names.entries {
                    visit(e, &names.text[start..e.end as usize]);
                    start = e.end as usize;
                }
            } else {
                let mut stmt = db.prepare(PROJECTION)?;
                let mut rows = stmt.query([])?;
                while let Some(r) = rows.next()? {
                    visit(
                        &project(r)?,
                        r.get_ref(1)?.as_str()?.to_lowercase().as_bytes(),
                    );
                }
            }
        }
        let mut stmt=db.prepare("SELECT a.id,a.root_id,r.path,a.relative_path,a.state,a.bytes,a.sha256,a.metadata,a.error
            FROM assets a JOIN roots r ON r.id=a.root_id WHERE a.id=?1 AND a.state='ready'")?;
        let mut page = Vec::new();
        for id in ids {
            let mut rows = stmt.query([id])?;
            if let Some(row) = rows.next()? {
                let item = crate::asset_row(row)?;
                if asset.is_some() {
                    if !self.matches(&item) {
                        continue;
                    }
                    total = 1;
                    if offset > 0 {
                        continue;
                    }
                }
                page.push(item);
            }
        }
        Ok((total, page))
    }
}

#[test]
fn paged_matches_are_literal_stable_and_fresh() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("file.db");
    let writer = Writer::open(&db)?;
    writer
        .db
        .execute("INSERT INTO roots VALUES(1,'folder','identity')", [])?;
    for id in 1..=7 {
        writer.db.execute(
            "INSERT INTO assets VALUES(?1,1,?2,42,'0','ready','hash',?3,NULL)",
            rusqlite::params![
                id,
                format!("MÈO%_{id}.MP4"),
                r#"{"kind":"video","duration_ms":5000,"video":{"height":1080}}"#
            ],
        )?;
    }
    let f = Filter::parse("mèo%_ ext:mp4 kind:video min:5 max:5 height:1080")?;
    let (count, page) = f.page(&db, None, 3, 2)?;
    assert_eq!(count, 7);
    assert_eq!(page[0]["asset_id"], 4);
    assert_eq!(page[1]["asset_id"], 5);
    writer
        .db
        .execute("UPDATE assets SET state='missing' WHERE id=4", [])?;
    assert_eq!(f.page(&db, None, 3, 1)?.1[0]["asset_id"], 5);
    assert_eq!(f.page(&db, Some(4), 0, 1)?.0, 0);
    assert_eq!(Filter::default().page(&db, None, 0, 2)?.0, 6);
    assert_eq!(Filter::parse("kind:audio")?.page(&db, None, 0, 1)?.0, 0);
    Ok(())
}

/// Remove catalog data only. This also works for disconnected drives.
pub fn forget(catalog: &Path, root: &Path) -> Result<()> {
    ensure!(catalog.is_file(), "catalog unavailable");
    let mut writer = Writer::open(catalog)?;
    let tx = writer.db.transaction()?;
    let id: i64 = tx.query_row("SELECT id FROM roots WHERE path=?1", [root.to_str()], |r| {
        r.get(0)
    })?;
    tx.execute("DELETE FROM assets WHERE root_id=?1", [id])?;
    tx.execute("DELETE FROM roots WHERE id=?1", [id])?;
    tx.commit()?;
    Ok(())
}

#[test]
fn combined_filters_preserve_unicode_and_exclude_unknown_duration() -> Result<()> {
    let r = serde_json::json!({"state":"ready","relative_path":"Mèo Xám.MP4","metadata":{"kind":"video","duration_ms":5100,"video":{"height":2160}}});
    assert!(Filter::parse("kind:video min:5 max:6 ext:mp4 height:1080 MÈO xám")?.matches(&r));
    for q in ["kind:image", "min:6", "max:5", "ext:wav", "height:4320"] {
        assert!(!Filter::parse(q)?.matches(&r));
    }
    assert!(Filter::parse("min:oops").is_err());
    assert!(!Filter::parse("max:1")?.matches(&serde_json::json!({"state":"ready"})));
    Ok(())
}
