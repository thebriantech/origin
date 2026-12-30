//! One small first-frame preview per source before expensive scene analysis.
use super::{
    Stop,
    store::{Writer, identity, reader, stamp},
};
use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, params};
use std::path::Path;

pub fn get(catalog: &Path, id: i64) -> Result<Option<Vec<u8>>> {
    let db = reader(catalog)?;
    if !db.table_exists(None, "posters")? {
        return Ok(None);
    }
    Ok(db
        .query_row(
            "SELECT p.png FROM posters p JOIN assets a ON a.id=p.asset_id
         WHERE a.id=?1 AND a.state='ready' AND p.digest=a.sha256",
            [id],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn generate(
    root: &Path,
    catalog: &Path,
    stop: &Stop,
    mut report: impl FnMut(usize, usize),
) -> Result<usize> {
    let root = root.canonicalize()?;
    let key = identity(&root)?;
    let writer = Writer::open(catalog)?;
    let db = &writer.db;
    db.execute_batch("CREATE TABLE IF NOT EXISTS posters(
        asset_id INTEGER PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
        digest TEXT NOT NULL, png BLOB NOT NULL);
        CREATE TRIGGER IF NOT EXISTS invalidate_poster AFTER UPDATE OF sha256 ON assets
        WHEN NEW.state='ready' BEGIN DELETE FROM posters WHERE asset_id=NEW.id AND digest<>NEW.sha256; END;")?;
    let source: i64 = db.query_row(
        "SELECT id FROM roots WHERE path=?1 AND identity=?2",
        params![root.to_str(), key],
        |r| r.get(0),
    )?;
    let mut stmt = db.prepare(
        "SELECT a.id,a.relative_path,a.bytes,a.modified_ns,a.sha256 FROM assets a
        WHERE a.root_id=?1 AND a.state='ready' AND json_extract(a.metadata,'$.kind')='video'
        AND NOT EXISTS(SELECT 1 FROM posters p WHERE p.asset_id=a.id AND p.digest=a.sha256)
        ORDER BY a.id",
    )?;
    let tasks = stmt
        .query_map([source], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, u64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let total = tasks.len();
    report(0, total);
    let mut failed = 0;
    for (n, (id, name, len, modified, digest)) in tasks.into_iter().enumerate() {
        stop.check()?;
        ensure!(
            identity(&root)? == key,
            "source changed while reading previews"
        );
        let path = root.join(name);
        let result = (|| -> Result<Vec<u8>> {
            let expected = (len, modified);
            ensure!(stamp(&path)? == expected, "file changed");
            let copy = db
                .prepare_cached(
                    "SELECT p.png FROM assets a
                CROSS JOIN posters p ON p.asset_id=a.id AND p.digest=?1
                WHERE a.state='ready' AND a.sha256=?1 LIMIT 1",
                )?
                .query_row([&digest], |r| r.get(0))
                .optional()?;
            let png = match copy {
                Some(bytes) => bytes,
                None => origin_media::frame(&origin_media::probe(&path)?, 0)?.png,
            };
            ensure!(stamp(&path)? == expected, "file changed");
            Ok(png)
        })();
        match result {
            Ok(png) => {
                db.execute(
                    "INSERT OR REPLACE INTO posters VALUES(?1,?2,?3)",
                    params![id, digest, png],
                )?;
            }
            Err(_) => failed += 1,
        }
        report(n + 1, total);
    }
    Ok(failed)
}
