use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use origin_media::{frame, kind, probe};
use serde_json::json;
use std::{
    fs::File,
    io::{self, Write},
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

#[derive(Parser)]
#[command(
    name = "origin",
    version,
    about = "Inspect local media and extract frame previews"
)]
struct Cli {
    /// SQLite catalog for indexing and sampling. Defaults to local app data.
    #[arg(long, global = true)]
    db: Option<PathBuf>,
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Persist metadata, skip unchanged files and retry unfinished jobs.
    Index {
        folder: PathBuf,
        /// Concurrent hashing and probe jobs (1 to 8).
        #[arg(long, default_value_t = 2)]
        workers: usize,
        /// Re-read every file even when its size and timestamp match.
        #[arg(long)]
        verify: bool,
    },
    /// Sample indexed videos, selecting scene changes by default.
    Sample {
        folder: PathBuf,
        /// Use fixed grid intervals instead of adaptive selection.
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
        interval_ms: Option<u32>,
        /// Global JPEG cache budget in MiB. Zero keeps timestamps only.
        #[arg(long, default_value_t = 256)]
        cache_mib: u32,
        /// Rebuild cached samples, including unchanged videos.
        #[arg(long)]
        refresh: bool,
    },
    /// List sampled timestamps, reasons and thumbnail sizes as JSON lines.
    Samples {
        #[arg(long)]
        asset_id: Option<i64>,
    },
    /// Export a cached JPEG without opening the original video.
    Thumbnail {
        sample_id: i64,
        #[arg(long)]
        output: PathBuf,
    },
    /// Show drive availability and job counts for each indexed root.
    Status,
    /// Stream stored metadata and errors, including offline locations.
    List {
        /// Only include copies with identical file contents.
        #[arg(long)]
        duplicates: bool,
    },
    /// Recursively print one JSON record per supported file.
    Scan { folder: PathBuf },
    /// Print metadata for one local file.
    Probe { file: PathBuf },
    /// Save a PNG of the first video frame at or after a playback offset.
    Frame {
        file: PathBuf,
        #[arg(long)]
        at_ms: u64,
        /// A new .png file. Existing files are never replaced.
        #[arg(long)]
        output: PathBuf,
    },
}

fn scan(folder: &Path, out: &mut impl Write) -> Result<()> {
    ensure!(
        folder.is_dir(),
        "expected a directory: {}",
        folder.display()
    );
    let mut failures = 0;
    for entry in WalkDir::new(folder).follow_links(false).sort_by_file_name() {
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) => {
                eprintln!("{err}");
                failures += 1;
                continue;
            }
        };
        let path = entry.path();
        if !entry.file_type().is_file() || kind(path).is_none() {
            continue;
        }
        match probe(path) {
            Ok(source) => writeln!(out, "{}", serde_json::to_string(&source)?)?,
            Err(err) => {
                eprintln!("{}: {err:#}", path.display());
                failures += 1;
            }
        }
    }
    ensure!(failures == 0, "scan finished with {failures} error(s)");
    Ok(())
}

fn main() -> Result<()> {
    let mut out = io::stdout().lock();
    let cli = Cli::parse();
    let catalog = || {
        cli.db
            .or_else(|| dirs::data_local_dir().map(|d| d.join("Origin").join("library.sqlite3")))
            .context("cannot locate app data, specify --db")
    };
    match cli.command {
        Action::Index {
            folder,
            workers,
            verify,
        } => {
            let db = catalog()?;
            let mut last = std::time::Instant::now();
            eprintln!("Catalog: {}", db.display());
            let stats = origin_index::index(&folder, &db, workers, verify, |p| {
                if last.elapsed().as_secs() >= 1 {
                    eprintln!(
                        "{} discovered, {} skipped, {} indexed, {} failed",
                        p.discovered, p.skipped, p.indexed, p.failed
                    );
                    last = std::time::Instant::now();
                }
            })?;
            writeln!(out, "{}", serde_json::to_string(&stats)?)?;
            ensure!(
                stats.failed == 0,
                "{} failed file(s), use list to inspect errors",
                stats.failed
            );
        }
        Action::Sample {
            folder,
            interval_ms,
            cache_mib,
            refresh,
        } => {
            use origin_media::sampling::Mode;
            let mode = interval_ms.map_or(Mode::Adaptive, Mode::Fixed);
            let stats = origin_index::sampling::run(
                &folder,
                &catalog()?,
                mode,
                u64::from(cache_mib) * 1024 * 1024,
                refresh,
                |path, e| eprintln!("{}: {e:#}", path.display()),
            )?;
            writeln!(out, "{}", serde_json::to_string(&stats)?)?;
            ensure!(stats.failed == 0, "{} video(s) failed", stats.failed);
        }
        Action::Samples { asset_id } => {
            origin_index::sampling::list(&catalog()?, asset_id, |row| Ok(writeln!(out, "{row}")?))?
        }
        Action::Thumbnail { sample_id, output } => {
            ensure!(
                output.extension().is_some_and(
                    |ext| ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg")
                ),
                "output must end in .jpg or .jpeg"
            );
            let data = origin_index::sampling::thumbnail(&catalog()?, sample_id)?;
            File::create_new(&output)
                .with_context(|| format!("cannot create {}", output.display()))?
                .write_all(&data)?;
            writeln!(out, "{}", json!({"sample_id":sample_id,"output":output}))?;
        }
        Action::Status => origin_index::status(&catalog()?, |row| Ok(writeln!(out, "{row}")?))?,
        Action::List { duplicates } => {
            origin_index::list(&catalog()?, duplicates, |row| Ok(writeln!(out, "{row}")?))?
        }
        Action::Scan { folder } => scan(&folder, &mut out)?,
        Action::Probe { file } => writeln!(out, "{}", serde_json::to_string(&probe(&file)?)?)?,
        Action::Frame {
            file,
            at_ms,
            output,
        } => {
            ensure!(
                output
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("png")),
                "output must end in .png"
            );
            let source = probe(&file)?;
            let preview = frame(&source, at_ms)?;
            File::create_new(&output)
                .with_context(|| format!("cannot create {}", output.display()))?
                .write_all(&preview.png)?;
            writeln!(
                out,
                "{}",
                json!({
                    "source_id":source.source_id, "requested_ms":at_ms, "at_ms":preview.at_ms, "output":output
                })
            )?;
        }
    }
    Ok(())
}
