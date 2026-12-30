mod mcp;
use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use origin_index::visual::{self, Input};
use origin_media::{frame, kind, probe};
use origin_vision::{MODEL, Text, Vision};
use serde_json::json;
use std::{
    fs::File,
    io::{self, Write},
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

#[derive(Parser)]
#[command(name = "origin", version, about = "Index and search local media")]
struct Cli {
    /// SQLite catalog for indexing and sampling. Defaults to local app data.
    #[arg(long, global = true)]
    db: Option<PathBuf>,
    /// Local SigLIP 2 directory for embed and search. Defaults to ORIGIN_MODEL_DIR.
    #[arg(long, global = true)]
    model_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Index local OCR on photos and sampled frames, or speech using whisper-cli.
    IndexWords {
        folder: PathBuf,
        #[arg(long)]
        speech: bool,
    },
    /// Search recognized text literally, or prefix a multilingual query with ~.
    SearchWords { query: String },
    /// Serve read-only media tools over MCP stdio.
    Mcp,
    /// Index CLAP audio windows for one registered folder. Include video tracks only on request.
    IndexSounds {
        folder: PathBuf,
        #[arg(long)]
        videos: bool,
    },
    /// Rank CLAP windows from a text description or reference sound.
    SearchSounds {
        #[arg(long, required_unless_present = "audio", conflicts_with = "audio")]
        text: Option<String>,
        #[arg(long)]
        audio: Option<PathBuf>,
        #[arg(long,default_value_t=10,value_parser=clap::value_parser!(u32).range(1..=100))]
        limit: u32,
    },
    /// Find a candidate timestamp for a short sound in a video or recording.
    LocateSound { reference: PathBuf, track: PathBuf },
    /// Encode all indexed images and sampled video frames, skipping completed work.
    Embed,
    /// Find visually similar sources by description or reference image.
    Search {
        #[arg(long, required_unless_present = "text", conflicts_with = "text")]
        image: Option<PathBuf>,
        #[arg(long, required_unless_present = "image")]
        text: Option<String>,
        /// Recheck the first six image matches against originals and refine video times.
        #[arg(long, requires = "image", conflicts_with = "text")]
        refine: bool,
        /// Number of sources to return, with one best frame per video.
        #[arg(long,default_value_t=5,value_parser=clap::value_parser!(u32).range(1..=100))]
        limit: u32,
    },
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
        /// Restrict sampling to one ready video ID from list.
        #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
        asset_id: Option<i64>,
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
    /// Cache first-frame thumbnails without analyzing entire videos.
    Posters { folder: PathBuf },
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
    let model_dir = || {
        cli.model_dir
            .or_else(|| std::env::var_os("ORIGIN_MODEL_DIR").map(PathBuf::from))
            .context("specify --model-dir or set ORIGIN_MODEL_DIR (see docs/VISION.md)")
    };
    match cli.command {
        Action::IndexWords { folder, speech } => {
            let db = catalog()?;
            let summary = origin_index::words::index(
                &db,
                &folder,
                speech,
                &origin_index::Stop::default(),
                |_, _| {},
            )?;
            if origin_vision::language::directory()?.is_dir() {
                origin_index::words::embed(
                    &db,
                    &folder,
                    origin_vision::language::MODEL,
                    &origin_index::Stop::default(),
                    origin_vision::language::lazy(),
                    |_, _| {},
                )?;
            }
            writeln!(out, "{}", serde_json::to_string(&summary)?)?;
            ensure!(summary.failed == 0, "recognition failed for some sources");
        }
        Action::SearchWords { query } => {
            for hit in origin_index::words::search(
                &catalog()?,
                &query,
                50,
                origin_vision::language::MODEL,
                origin_vision::language::lazy(),
            )? {
                writeln!(out, "{}", serde_json::to_string(&hit)?)?;
            }
        }
        Action::Mcp => mcp::serve(
            &catalog()?,
            model_dir().ok().as_deref(),
            io::stdin().lock(),
            &mut out,
        )?,
        Action::IndexSounds { folder, videos } => {
            let mut audio = origin_vision::clap::Audio::load(&model_dir()?)?;
            let summary = origin_index::sounds::index(
                &catalog()?,
                &folder,
                origin_vision::clap::MODEL,
                videos,
                &origin_index::Stop::default(),
                |pcm| audio.encode(pcm),
                |_, _| {},
            )?;
            writeln!(out, "{}", serde_json::to_string(&summary)?)?;
            ensure!(summary.failed == 0, "sound decoding failures");
        }
        Action::SearchSounds { text, audio, limit } => {
            let dir = model_dir()?;
            let vector = match (text, audio.as_deref()) {
                (Some(q), None) => origin_vision::clap::text(&dir, &q)?,
                (None, Some(path)) => origin_vision::clap::Audio::load(&dir)?
                    .encode(&origin_media::audio::excerpt(path, 0)?)?,
                _ => anyhow::bail!("choose one sound query"),
            };
            let db = catalog()?;
            let mut hits = origin_index::sounds::search(
                &db,
                origin_vision::clap::MODEL,
                &vector,
                limit as usize,
            )?;
            if let Some(path) = audio {
                origin_index::sounds::refine(&db, origin_vision::clap::MODEL, &path, &mut hits)?;
            }
            for hit in hits {
                writeln!(out, "{}", serde_json::to_string(&hit)?)?;
            }
        }
        Action::LocateSound { reference, track } => {
            let hit = origin_media::audio::locate(&reference, &track)?;
            writeln!(out, "{}", json!({"track":track, "candidate": hit}))?;
        }
        Action::Embed => {
            let db = catalog()?;
            ensure!(db.is_file(), "run index before embed");
            let mut model = Vision::load(&model_dir()?)?;
            let mut count = 0;
            let mut last = std::time::Instant::now();
            let stats = visual::embed(
                &db,
                MODEL,
                |input| {
                    let vector = match input {
                        Input::Image(path) => model.image(path)?,
                        Input::Preview(jpeg) => model.preview(jpeg)?,
                    };
                    count += 1;
                    if last.elapsed().as_secs() >= 2 {
                        eprintln!("{count} encoded");
                        last = std::time::Instant::now();
                    }
                    Ok(vector)
                },
                |path, e| eprintln!("{}: {e:#}", path.display()),
            )?;
            writeln!(out, "{}", serde_json::to_string(&stats)?)?;
            if stats.unsampled_videos > 0 {
                eprintln!("Run sample on folders with unsampled videos, then rerun embed.");
            }
            ensure!(
                stats.failed_assets == 0,
                "{} asset(s) failed",
                stats.failed_assets
            );
        }
        Action::Search {
            image,
            text,
            limit,
            refine,
        } => {
            let db = catalog()?;
            ensure!(db.is_file(), "run index and embed before search");
            let dir = model_dir()?;
            let query = match (image.as_deref(), text) {
                (Some(path), None) => Vision::load(&dir)?.image(path)?,
                (None, Some(prompt)) => Text::load(&dir)?.query(&prompt)?,
                _ => anyhow::bail!("specify one of --image or --text"),
            };
            let hits = if refine {
                visual::search_refined(
                    &db,
                    MODEL,
                    &query,
                    limit as usize,
                    image.as_deref().context("--refine requires --image")?,
                )?
            } else {
                visual::search(&db, MODEL, &query, limit as usize)?
            };
            if hits.is_empty() {
                eprintln!("No indexed visuals for this model. Run sample and embed.");
            }
            for hit in hits {
                writeln!(out, "{}", serde_json::to_string(&hit)?)?;
            }
        }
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
            asset_id,
            cache_mib,
            refresh,
        } => {
            use origin_media::sampling::Mode;
            let mode = interval_ms.map_or(Mode::Adaptive, Mode::Fixed);
            let stats = origin_index::sampling::run_selected(
                &folder,
                &catalog()?,
                origin_index::sampling::Options {
                    mode,
                    budget: u64::from(cache_mib) * 1024 * 1024,
                    refresh,
                    asset_id,
                },
                |path, e| eprintln!("{}: {e:#}", path.display()),
                |_, _| {},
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
        Action::Posters { folder } => {
            let mut total = 0;
            let failed = origin_index::posters::generate(
                &folder,
                &catalog()?,
                &origin_index::Stop::default(),
                |_, n| total = n,
            )?;
            writeln!(out, "{}", json!({"created":total-failed,"failed":failed}))?;
            ensure!(failed == 0, "some posters could not be generated");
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
