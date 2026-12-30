use std::{fs, path::Path, time::UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use walkdir::WalkDir;

use crate::Progress;

fn text(path: &Path) -> Result<&str> {
    path.to_str().context("catalog paths must be valid UTF-8")
}

pub(crate) fn identity(path: &Path) -> Result<String> {
    Ok(serde_json::to_string(&file_id::get_file_id(path)?)?)
}

pub(crate) fn stamp(path: &Path) -> Result<(u64, String)> {
    let meta = path.symlink_metadata()?;
    ensure!(meta.is_file(), "expected a regular file");
    let time = match meta.modified()?.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_nanos().to_string(),
        Err(e) => format!("-{}", e.duration().as_nanos()),
    };
    Ok((meta.len(), time))
}

fn validate(db: &Connection) -> Result<()> {
    let version: (i64, i64) = db.query_row(
        "SELECT application_id, user_version FROM pragma_application_id, pragma_user_version",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    ensure!(
        matches!(version, (0x4f524947, 1..=3)),
        "not a supported Origin catalog"
    );
    Ok(())
}

pub(crate) fn reader(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    validate(&db)?;
    Ok(db)
}

pub(crate) struct Writer {
    pub db: Connection,
    _lock: fs::File,
}

impl Writer {
    pub fn open(path: &Path) -> Result<Self> {
        ensure!(
            matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("sqlite" | "sqlite3" | "db")
            ),
            "catalog path must end in .db, .sqlite or .sqlite3"
        );
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut lock_path = path.as_os_str().to_owned();
        lock_path.push(".lock");
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(lock_path)?;
        lock.try_lock()
            .context("cannot lock catalog for indexing")?;
        let mut db = Connection::open(path)?;
        if db.query_row("PRAGMA page_count", [], |row| row.get::<_, u64>(0))? == 0 {
            let tx = db.transaction()?;
            tx.execute_batch(include_str!("schema.sql"))?;
            tx.commit()?;
        }
        validate(&db)?;
        if db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? == 1 {
            let tx = db.transaction()?;
            tx.execute_batch(include_str!("samples.sql"))?;
            tx.commit()?;
        }
        if db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? == 2 {
            let tx = db.transaction()?;
            tx.execute_batch(include_str!("visual.sql"))?;
            tx.commit()?;
        }
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;
                          PRAGMA cache_size=-8192; PRAGMA temp_store=FILE;",
        )?;
        Ok(Self { db, _lock: lock })
    }

    // A failed walk rolls back every change, including missing-file detection.
    // The seen set is disk-backed and is not written to the main catalog.
    pub fn discover(
        &mut self,
        root: &Path,
        key: &str,
        verify: bool,
        stats: &mut Progress,
        report: &mut impl FnMut(&Progress),
        stop: &crate::Stop,
    ) -> Result<i64> {
        let tx = self.db.transaction()?;
        // Never count the same path twice when someone indexes a subtree
        // of an already registered source (or its parent).
        {
            let mut roots = tx.prepare("SELECT path FROM roots")?;
            for existing in roots.query_map([], |r| r.get::<_, String>(0))? {
                let existing = existing?;
                let path = Path::new(&existing);
                ensure!(
                    path == root || !(root.starts_with(path) || path.starts_with(root)),
                    "source overlaps an existing root: {existing}"
                );
            }
        }
        tx.execute(
            "INSERT INTO roots(path,identity) VALUES(?1,?2) ON CONFLICT(path) DO NOTHING",
            params![text(root)?, key],
        )?;
        let (id, stored): (i64, String) = tx.query_row(
            "SELECT id,identity FROM roots WHERE path=?1",
            [text(root)?],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        ensure!(
            stored == key,
            "different drive or folder at this path; original catalog preserved"
        );
        tx.execute_batch("CREATE TEMP TABLE seen(id INTEGER PRIMARY KEY)")?;
        {
            let mut lookup = tx.prepare(
                "SELECT id,bytes,modified_ns,state FROM assets
                 WHERE root_id=?1 AND relative_path=?2",
            )?;
            let mut enqueue = tx.prepare(
                "INSERT INTO assets(root_id,relative_path,bytes,modified_ns,state)
                 VALUES(?1,?2,?3,?4,'pending')
                 ON CONFLICT(root_id,relative_path) DO UPDATE SET
                    bytes=excluded.bytes,modified_ns=excluded.modified_ns,state='pending',
                    metadata=NULL,sha256=NULL,error=NULL RETURNING id",
            )?;
            let mut seen = tx.prepare("INSERT INTO seen VALUES(?1)")?;
            for item in WalkDir::new(root).follow_links(false) {
                stop.check()?;
                let entry = item?;
                if !entry.file_type().is_file() || origin_media::kind(entry.path()).is_none() {
                    continue;
                }
                let path = entry.path();
                let relative = text(path.strip_prefix(root)?)?;
                let (size, modified) = stamp(path).with_context(|| path.display().to_string())?;
                let old = lookup
                    .query_row(params![id, relative], |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, u64>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                        ))
                    })
                    .optional()?;
                let asset = match old {
                    Some((asset, n, m, state))
                        if !verify
                            && state == "ready"
                            && (n, m.as_str()) == (size, modified.as_str()) =>
                    {
                        stats.skipped += 1;
                        asset
                    }
                    _ => enqueue.query_row(params![id, relative, size, modified], |r| {
                        r.get::<_, i64>(0)
                    })?,
                };
                seen.execute([asset])?;
                stats.discovered += 1;
                if stats.discovered.is_multiple_of(256) {
                    report(stats);
                }
            }
        }
        ensure!(identity(root)? == key, "source changed during discovery");
        stats.missing = tx.execute(
            "UPDATE assets SET state='missing' WHERE root_id=?1 AND state!='missing'
             AND id NOT IN (SELECT id FROM seen)",
            [id],
        )?;
        tx.execute_batch("DROP TABLE seen")?;
        tx.commit()?;
        Ok(id)
    }
}
