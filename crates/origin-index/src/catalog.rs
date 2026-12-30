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
