//! Incremental local catalog. Discovery and checkpoints share a single writer.
pub mod catalog;
mod lock;
pub mod posters;
pub mod queue;
pub mod sampling;
mod snapshot;
pub mod sounds;
mod store;
pub mod visual;
pub mod words;

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::mpsc::sync_channel,
    thread,
};
use store::{Writer, identity, stamp};

#[derive(Default, Debug, Serialize)]
pub struct Progress {
    #[serde(skip)]
    pub discovery_complete: bool,
    pub discovered: usize,
    pub skipped: usize,
    pub indexed: usize,
    pub failed: usize,
    /// Newly missing locations in this scan only.
    pub missing: usize,
    pub bytes_hashed: u64,
}

struct Job {
    id: i64,
    file: PathBuf,
    size: u64,
    modified: String,
}

struct Completed {
    digest: String,
    metadata: String,
}

/// Cooperative interruption leaves committed units intact and unfinished units retryable.
#[derive(Default, Debug, Clone)]
pub struct Stop(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Stop {
    pub fn request(&self) {
        self.0.store(true, std::sync::atomic::Ordering::Release);
    }
    pub fn check(&self) -> Result<()> {
        ensure!(
            !self.0.load(std::sync::atomic::Ordering::Acquire),
            "indexing interrupted"
        );
        Ok(())
    }
}

fn process(job: &Job, stop: &Stop) -> Result<Completed> {
    let check = || -> Result<()> {
        let (n, m) = stamp(&job.file)?;
        ensure!(
            n == job.size && m == job.modified,
            "file changed during indexing"
        );
        Ok(())
    };
    check()?;
    let source = origin_media::probe(&job.file)?;
    let mut file = File::open(&job.file)?;
    let mut buffer = vec![0; 256 * 1024];
    let mut hash = Sha256::new();
    let mut total = 0;
    loop {
        stop.check()?;
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        total += read as u64;
        ensure!(total <= job.size, "file grew while hashing");
        hash.update(&buffer[..read]);
    }
    ensure!(total == job.size, "file shrank while hashing");
    check()?;
    // The catalog owns the root and relative path. Avoid embedding the
    // probe's temporary absolute identifier in cached metadata.
    let mut metadata = serde_json::to_value(source)?;
    metadata
        .as_object_mut()
        .context("invalid probe result")?
        .remove("source_id");
    Ok(Completed {
        digest: format!("{:x}", hash.finalize()),
        metadata: metadata.to_string(),
    })
}

fn checkpoint(
    db: &Connection,
    job: &Job,
    result: Result<Completed>,
    stats: &mut Progress,
) -> Result<()> {
    match result {
        Ok(item) => {
            db.prepare_cached("UPDATE assets SET state='ready',sha256=?1,metadata=?2 WHERE id=?3")?
                .execute(params![item.digest, item.metadata, job.id])?;
            stats.indexed += 1;
            stats.bytes_hashed += job.size;
        }
        Err(err) => {
            db.prepare_cached("UPDATE assets SET state='failed',error=?1 WHERE id=?2")?
                .execute(params![format!("{err:#}"), job.id])?;
            stats.failed += 1;
        }
    }
    Ok(())
}

/// A crash leaves in-flight rows pending. Repeating the command rechecks
/// discovery, skips completed files and retries pending and failed work.
pub fn index(
    root: &Path,
    catalog: &Path,
    workers: usize,
    verify: bool,
    report: impl FnMut(&Progress),
) -> Result<Progress> {
    index_until(root, catalog, workers, verify, &Stop::default(), report)
}

pub fn index_until(
    root: &Path,
    catalog: &Path,
    workers: usize,
    verify: bool,
    stop: &Stop,
    mut report: impl FnMut(&Progress),
) -> Result<Progress> {
    ensure!(
        (1..=8).contains(&workers),
        "workers must be between 1 and 8"
    );
    let root = root
        .canonicalize()
        .with_context(|| format!("source unavailable: {}", root.display()))?;
    ensure!(root.is_dir(), "expected a directory");
    let key = identity(&root)?;
    let mut writer = Writer::open(catalog)?;
    let mut stats = Progress::default();
    let id = writer.discover(&root, &key, verify, &mut stats, &mut report, stop)?;
    stats.discovery_complete = true;
    report(&stats);
    if stats.skipped == stats.discovered {
        return Ok(stats);
    }
    let mut next = writer.db.prepare(
        "SELECT id,relative_path,bytes,modified_ns FROM assets
         WHERE root_id=?1 AND state='pending' AND id>?2 ORDER BY id LIMIT 1",
    )?;
    let mut cursor = 0;
    // Fetch only the next row. The cursor excludes active jobs, which stay
    // pending on disk until checkpointed. No DB transaction spans media I/O.
    let mut dispatch = |sender: &std::sync::mpsc::SyncSender<Job>| -> Result<bool> {
        stop.check()?;
        let job = next
            .query_row(params![id, cursor], |r| {
                Ok(Job {
                    id: r.get(0)?,
                    file: root.join(r.get::<_, String>(1)?),
                    size: r.get(2)?,
                    modified: r.get(3)?,
                })
            })
            .optional()?;
        let Some(job) = job else { return Ok(false) };
        cursor = job.id;
        sender
            .send(job)
            .map_err(|_| anyhow::anyhow!("index worker stopped"))?;
        Ok(true)
    };
    // One slot per worker so a large clip never stalls the other workers.
    // A single thread owns SQLite and publishes the completed results.
    thread::scope(|scope| -> Result<()> {
        let (done, results) = sync_channel(workers);
        let mut senders = Vec::new();
        for slot in 0..workers {
            let (send, receive) = sync_channel::<Job>(1);
            if !dispatch(&send)? {
                break;
            }
            senders.push(Some(send));
            let done = done.clone();
            scope.spawn(move || {
                for job in receive {
                    let result = process(&job, stop);
                    if done.send((slot, job, result)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(done);
        for (slot, job, result) in results {
            ensure!(identity(&root)? == key, "source changed during indexing");
            stop.check()?;
            checkpoint(&writer.db, &job, result, &mut stats)?;
            report(&stats);
            if let Some(sender) = senders[slot].take()
                && dispatch(&sender)?
            {
                senders[slot] = Some(sender);
            }
        }
        Ok(())
    })?;
    Ok(stats)
}

/// Evaluate availability at read time. Unplugged roots keep their metadata.
pub fn status(catalog: &Path, mut emit: impl FnMut(Value) -> Result<()>) -> Result<()> {
    let db = store::reader(catalog)?;
    let mut statement = db.prepare(
        "SELECT r.id,r.path,r.identity,
         count(a.id) FILTER(WHERE state='ready'),count(a.id) FILTER(WHERE state='pending'),
         count(a.id) FILTER(WHERE state='failed'),count(a.id) FILTER(WHERE state='missing')
         FROM roots r LEFT JOIN assets a ON a.root_id=r.id GROUP BY r.id ORDER BY r.id",
    )?;
    let mut rows = statement.query([])?;
    while let Some(r) = rows.next()? {
        let path: String = r.get(1)?;
        let stored: String = r.get(2)?;
        let availability = match identity(Path::new(&path)) {
            Ok(key) if key == stored => "online",
            Ok(_) => "different_root",
            Err(_) => "offline",
        };
        emit(
            json!({"root_id":r.get::<_,i64>(0)?,"root":path,"availability":availability,
            "ready":r.get::<_,usize>(3)?,"pending":r.get::<_,usize>(4)?,
            "failed":r.get::<_,usize>(5)?,"missing":r.get::<_,usize>(6)?}),
        )?;
    }
    Ok(())
}

/// Stream one record per location, including separate copies of identical bytes.
pub fn list(
    catalog: &Path,
    duplicates: bool,
    mut emit: impl FnMut(Value) -> Result<()>,
) -> Result<()> {
    let db = store::reader(catalog)?;
    let mut statement = db.prepare(
        "SELECT a.id,a.root_id,r.path,a.relative_path,a.state,a.bytes,a.sha256,a.metadata,a.error
         FROM assets a JOIN roots r ON r.id=a.root_id
         WHERE ?1=0 OR (a.state='ready' AND a.sha256 IN
           (SELECT sha256 FROM assets WHERE state='ready' GROUP BY sha256 HAVING count(*)>1))
         ORDER BY a.id",
    )?;
    let mut rows = statement.query([duplicates])?;
    while let Some(r) = rows.next()? {
        emit(asset_row(r)?)?;
    }
    Ok(())
}

fn asset_row(r: &rusqlite::Row<'_>) -> Result<Value> {
    let metadata: Option<String> = r.get(7)?;
    Ok(
        json!({"asset_id":r.get::<_,i64>(0)?,"root_id":r.get::<_,i64>(1)?,
            "root":r.get::<_,String>(2)?,"relative_path":r.get::<_,String>(3)?,
            "state":r.get::<_,String>(4)?,"bytes":r.get::<_,u64>(5)?,
            "sha256":r.get::<_,Option<String>>(6)?,
            "metadata":metadata.as_deref().map(serde_json::from_str::<Value>).transpose()?,
            "error":r.get::<_,Option<String>>(8)?}),
    )
}
