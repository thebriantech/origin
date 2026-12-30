//! Single desktop scheduler per catalog. A separate database lets the UI
//! persist pause/cancel even during the catalog's discovery transaction.
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: i64,
    pub root: PathBuf,
    pub state: String,
    pub detail: String,
}

#[derive(Debug, Default, Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub light: bool,
    pub quick: bool,
    pub ocr: bool,
    pub speech: bool,
    pub tracks: bool,
    pub monitor: bool,
}

pub struct Queue {
    db: Connection,
    _lease: File,
}

impl Queue {
    pub fn open(catalog: &Path) -> Result<Self> {
        if let Some(dir) = catalog.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut name = catalog.as_os_str().to_owned();
        name.push(".jobs");
        let mut lock = name.clone();
        lock.push(".lock");
        let lease = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock)?;
        lease
            .try_lock()
            .context("Another window manages this queue")?;
        let db = Connection::open(Path::new(&name))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS jobs(
            id INTEGER PRIMARY KEY AUTOINCREMENT, path TEXT UNIQUE NOT NULL,
            state TEXT NOT NULL CHECK(state IN ('queued','running','paused','failed')),
            detail TEXT NOT NULL DEFAULT '');
            CREATE TABLE IF NOT EXISTS preferences (id INTEGER PRIMARY KEY, settings TEXT NOT NULL);
            UPDATE jobs SET state='queued' WHERE state='running';",
        )?;
        Ok(Self { db, _lease: lease })
    }

    pub fn settings(&self) -> Result<Settings> {
        let json: Option<String> = self
            .db
            .query_row("SELECT settings FROM preferences WHERE id=1", [], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(serde_json::from_str(json.as_deref().unwrap_or("{}"))?)
    }

    pub fn save(&self, settings: Settings) -> Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO preferences VALUES(1,?1)",
            [serde_json::to_string(&settings)?],
        )?;
        Ok(())
    }

    pub fn push(&self, root: &Path) -> Result<()> {
        ensure!(root.is_absolute(), "expected an absolute source path");
        self.db.execute(
            "INSERT INTO jobs(path,state) VALUES(?1,'queued')
            ON CONFLICT(path) DO UPDATE SET state='queued',detail='' WHERE jobs.state='failed'",
            [root.to_str().context("invalid source path")?],
        )?;
        Ok(())
    }

    pub fn entries(&self) -> Result<Vec<Entry>> {
        let mut stmt = self
            .db
            .prepare("SELECT id,path,state,detail FROM jobs ORDER BY state!='running',id")?;
        Ok(stmt.query_map([], row)?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn claim(&self) -> Result<Option<Entry>> {
        Ok(self
            .db
            .query_row(
                "UPDATE jobs SET state='running'
            WHERE id=(SELECT min(id) FROM jobs WHERE state='queued')
            AND NOT EXISTS(SELECT 1 FROM jobs WHERE state='running')
            RETURNING id,path,state,detail",
                [],
                row,
            )
            .optional()?)
    }

    pub fn pause(&self, id: i64) -> Result<()> {
        self.db.execute(
            "UPDATE jobs SET state='paused' WHERE id=?1 AND state IN ('running','queued')",
            [id],
        )?;
        Ok(())
    }

    pub fn resume(&self, id: i64) -> Result<()> {
        self.db.execute(
            "UPDATE jobs SET state='queued',detail='' WHERE id=?1 AND state IN ('paused','failed')",
            [id],
        )?;
        Ok(())
    }

    pub fn cancel(&self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM jobs WHERE id=?1", [id])?;
        Ok(())
    }

    // A late completion must never consume a pause, retry or replacement job.
    pub fn finish(&self, id: i64, error: Option<&str>) -> Result<()> {
        if let Some(reason) = error {
            self.db.execute(
                "UPDATE jobs SET state='failed',detail=?2 WHERE id=?1 AND state='running'",
                params![id, reason],
            )?;
        } else {
            self.db
                .execute("DELETE FROM jobs WHERE id=?1 AND state='running'", [id])?;
        }
        Ok(())
    }
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Entry> {
    Ok(Entry {
        id: r.get(0)?,
        root: r.get::<_, String>(1)?.into(),
        state: r.get(2)?,
        detail: r.get(3)?,
    })
}

#[test]
fn restart_preserves_intent_and_isolates_catalogs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("demo.db");
    let open = || Queue::open(&db);
    let q = open()?;
    assert!(open().is_err());
    let a = dir.path().join("Tư liệu");
    q.push(&a)?;
    q.push(&a)?;
    q.push(&dir.path().join("B"))?;
    assert_eq!(q.entries()?.len(), 2);
    let first = q.claim()?.unwrap();
    assert_eq!(first.root, a);
    assert!(q.claim()?.is_none());
    q.pause(first.id)?;
    q.finish(first.id, None)?;
    let second = q.claim()?.unwrap();
    q.save(Settings {
        light: true,
        ..Settings::default()
    })?;
    drop(q);
    let q = open()?;
    assert!(q.settings()?.light);
    assert_eq!(q.claim()?.unwrap(), second);
    q.finish(second.id, Some("offline"))?;
    assert!(q.claim()?.is_none());
    q.resume(first.id)?;
    assert_eq!(q.claim()?.unwrap(), first);
    q.cancel(first.id)?;
    q.push(&a)?;
    q.finish(first.id, None)?;
    assert_ne!(q.claim()?.unwrap().id, first.id);
    q.resume(second.id)?;
    assert!(!db.exists());
    Ok(())
}
