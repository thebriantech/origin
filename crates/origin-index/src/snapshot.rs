//! Share immutable indexes across readers of one catalog. SQLite data_version
//! is only comparable on the same connection, so retain a read-only observer.
use crate::store::{identity, reader};
use anyhow::Result;
use rusqlite::Connection;
use std::{
    path::Path,
    sync::{Arc, Mutex, Once},
    time::{Duration, Instant},
};

const IDLE: Duration = Duration::from_secs(90);

struct Entry<T> {
    id: String,
    key: String,
    observer: Connection,
    version: i64,
    value: Option<Arc<T>>,
    used: Instant,
}

pub(crate) struct Cache<T> {
    entry: Mutex<Option<Entry<T>>>,
    started: Once,
}

fn version(db: &Connection) -> Result<i64> {
    Ok(db.pragma_query_value(None, "data_version", |r| r.get(0))?)
}

impl<T: Send + Sync + 'static> Cache<T> {
    pub const fn new() -> Self {
        Self {
            entry: Mutex::new(None),
            started: Once::new(),
        }
    }

    /// Return the transaction that matches the cached data. The caller owns
    /// the read-only connection until it has fetched all requested metadata.
    pub fn get(
        &'static self,
        path: &Path,
        key: &str,
        build: impl FnOnce(&Connection) -> Result<Option<T>>,
    ) -> Result<(Connection, Option<Arc<T>>)> {
        self.started.call_once(|| {
            let _ = std::thread::Builder::new()
                .name("origin-cache".into())
                .spawn(move || {
                    loop {
                        std::thread::sleep(Duration::from_secs(15));
                        let Ok(mut slot) = self.entry.lock() else {
                            return;
                        };
                        if slot.as_ref().is_some_and(|c| c.used.elapsed() >= IDLE) {
                            *slot = None;
                        }
                    }
                });
        });
        let mut slot = self.entry.lock().unwrap_or_else(|e| e.into_inner());
        let path = path.canonicalize()?;
        let id = format!("{}:{}", path.display(), identity(&path)?);
        if slot.as_ref().is_none_or(|e| e.id != id || e.key != key) {
            *slot = Some(Entry {
                id,
                key: key.to_owned(),
                observer: reader(&path)?,
                version: -1,
                value: None,
                used: Instant::now(),
            });
        }
        let e = slot.as_mut().unwrap();
        let before = version(&e.observer)?;
        let db = reader(&path)?;
        // Let SQLite map read-only database pages where supported. WAL pages
        // and unsupported VFS implementations still take the regular read path.
        #[cfg(target_pointer_width = "64")]
        let _ = db.pragma_update(None, "mmap_size", 256i64 << 20);
        db.execute_batch("BEGIN; SELECT 1 FROM roots LIMIT 1;")?;
        let after = version(&e.observer)?;
        if before != after || e.version != before {
            e.value = None;
            e.version = -1;
            let value = build(&db)?.map(Arc::new);
            // A writer raced the snapshot. Use these results only for this request.
            if before != after || version(&e.observer)? != after {
                return Ok((db, value));
            }
            e.value = value;
            e.version = after;
        }
        e.used = Instant::now();
        Ok((db, e.value.clone()))
    }
}

#[test]
fn committed_changes_invalidate_but_never_mix_snapshots() -> Result<()> {
    static CACHE: Cache<i64> = Cache::new();
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test.db");
    let writer = crate::store::Writer::open(&path)?;
    let read = |db: &Connection| -> Result<Option<i64>> {
        Ok(Some(db.query_row(
            "SELECT count(*) FROM roots",
            [],
            |r| r.get(0),
        )?))
    };
    let (old, v) = CACHE.get(&path, "a", read)?;
    assert_eq!(*v.unwrap(), 0);
    let _ = CACHE.get(&path, "a", |_| panic!("unnecessary rebuild"))?;
    writer
        .db
        .execute("INSERT INTO roots VALUES(1,'p','id')", [])?;
    let (_, v) = CACHE.get(&path, "a", read)?;
    assert_eq!(*v.unwrap(), 1);
    assert_eq!(read(&old)?, Some(0));
    Ok(())
}
