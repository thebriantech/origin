use super::*;
use origin_index::{Stop, sampling, sounds, visual};
use origin_vision::{Vision, clap as audio};
use rusqlite::{Connection, OpenFlags};

#[derive(clap::Args)]
pub struct Args {
    /// Folder containing media. Originals are read only.
    root: PathBuf,
    #[arg(long)]
    out: PathBuf,
    #[arg(long,default_value_t=2,value_parser=clap::value_parser!(u8).range(1..=8))]
    workers: u8,
    #[arg(long,default_value_t=2,value_parser=clap::value_parser!(u8).range(1..=20))]
    passes: u8,
    /// Label the run as generated media in reports.
    #[arg(long)]
    generated: bool,
    /// Enable video posters. Implied by --scenes or --vision-dir.
    #[arg(long)]
    posters: bool,
    /// Decode and adaptively sample entire clips.
    #[arg(long)]
    scenes: bool,
    /// Encode images, posters and any sampled frames.
    #[arg(long)]
    vision_dir: Option<PathBuf>,
    /// Encode standalone sound effects.
    #[arg(long)]
    clap_dir: Option<PathBuf>,
    /// Also encode audio tracks from video.
    #[arg(long, requires = "clap_dir")]
    tracks: bool,
}

fn inventory(db: &Path) -> Result<Value> {
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut groups = json!({});
    let mut q=conn.prepare("SELECT json_extract(metadata,'$.kind'),count(*),sum(bytes),sum(coalesce(json_extract(metadata,'$.duration_ms'),0)) FROM assets WHERE state='ready' GROUP BY 1")?;
    let mut r = q.query([])?;
    while let Some(row) = r.next()? {
        groups[row.get::<_, String>(0)?] = json!({"files":row.get::<_,u64>(1)?,"bytes":row.get::<_,u64>(2)?,"duration_ms":row.get::<_,u64>(3)?});
    }
    Ok(groups)
}

fn encode(
    db: &Path,
    dir: &Path,
    model: &mut std::cell::OnceCell<Result<Vision>>,
) -> Result<(Value, usize)> {
    let t = Instant::now();
    let mut load = Duration::ZERO;

    let stats = visual::embed(
        db,
        origin_vision::MODEL,
        |x| {
            model.get_or_init(|| {
                let start = Instant::now();
                let r = Vision::load(dir);
                load = start.elapsed();
                r
            });
            let v = model
                .get_mut()
                .unwrap()
                .as_mut()
                .map_err(|_| anyhow::anyhow!("vision initialization failed"))?;
            match x {
                visual::Input::Image(p) => v.image(p),
                visual::Input::Preview(bytes) => v.preview(bytes),
            }
        },
        |_, _| {},
    )?;
    if let Some(Err(e)) = model.get() {
        anyhow::bail!("{e:#}");
    }
    Ok((
        json!({"elapsed_ms":ms(t.elapsed()),"load_ms":ms(load),"counts":stats}),
        stats.failed_assets,
    ))
}

fn pass(args: &Args, root: &Path, db: &Path) -> Result<(Value, usize)> {
    let start = Instant::now();
    let mut walk = None;
    let stats = origin_index::index(root, db, args.workers.into(), false, |p| {
        if p.discovery_complete && walk.is_none() {
            walk = Some(start.elapsed());
        }
    })?;
    let catalog = start.elapsed();
    let discovery = walk.context("discovery incomplete")?;
    let processing = catalog.saturating_sub(discovery);
    let mut errors = stats.failed;
    let mut row = json!({"catalog":{"elapsed_ms":ms(catalog),"discover_ms":ms(discovery),
        "probe_hash_commit_ms":ms(processing),"counts":stats,
        "effective_mib_s":(stats.bytes_hashed>0 && !processing.is_zero()).then_some(stats.bytes_hashed as f64/1048576./processing.as_secs_f64())}});
    let stop = Stop::default();
    let mut model = std::cell::OnceCell::new();
    if args.posters || args.scenes || args.vision_dir.is_some() {
        let t = Instant::now();
        let failures = origin_index::posters::generate(root, db, &stop, |_, _| {})?;
        row["posters"] = json!({"elapsed_ms":ms(t.elapsed()),"failed":failures});
        errors += failures;
    }
    if let Some(dir) = &args.vision_dir {
        let (report, n) = encode(db, dir, &mut model)?;
        row["overview"] = report;
        errors += n;
    }
    if let Some(dir) = &args.clap_dir {
        let t = Instant::now();
        let mut session = None;
        let mut load = Duration::ZERO;
        let counts = sounds::index(
            db,
            root,
            audio::MODEL,
            args.tracks,
            &stop,
            |pcm| {
                if session.is_none() {
                    let begin = Instant::now();
                    session = Some(audio::Audio::load(dir)?);
                    load = begin.elapsed();
                }
                session.as_mut().unwrap().encode(pcm)
            },
            |_, _| {},
        )?;
        row["sound"] = json!({"elapsed_ms":ms(t.elapsed()),"load_ms":ms(load),"counts":counts});
        errors += counts.failed;
    }
    if args.scenes {
        let t = Instant::now();
        let stats = sampling::run(
            root,
            db,
            origin_media::sampling::Mode::Adaptive,
            256 * 1024 * 1024,
            false,
            |_, _| {},
        )?;
        row["sampling"] = json!({"elapsed_ms":ms(t.elapsed()),"counts":stats});
        errors += stats.failed;
        if let Some(dir) = &args.vision_dir {
            let (report, n) = encode(db, dir, &mut model)?;
            row["scenes"] = report;
            errors += n;
        }
    }
    row["total_ms"] = json!(ms(start.elapsed()));
    row["ready"] = inventory(db)?;
    row["database_bytes"] = json!(fs::metadata(db)?.len());
    row["stage_failures"] = json!(errors);
    Ok((row, errors))
}

pub fn run(args: Args) -> Result<()> {
    let root = args.root.canonicalize()?;
    ensure!(root.is_dir(), "choose a media directory");
    let dir = create_run(&args.out, Some(&root))?;
    let db = dir.join("real.db");
    let mut passes = Vec::new();
    let mut errors = 0;
    for i in 1..=args.passes {
        eprintln!("Pass {i}/{}", args.passes);
        let (mut row, n) = pass(&args, &root, &db)?;
        errors += n;
        row["pass"] = json!(i);
        save(&dir, &format!("pass-{i}.json"), &row)?;
        println!("{}", row);
        passes.push(row);
    }
    let version = std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .ok()
        .and_then(|r| String::from_utf8(r.stdout).ok())
        .and_then(|s| s.lines().next().map(str::to_owned));
    let result = json!({"schema":1,"mode":if args.generated {"generated-index"}else{"real-index"},"host":environment(),"workers":args.workers,
        "ffmpeg":version,"tracks":args.tracks,"vision_model":args.vision_dir.map(|_|origin_vision::MODEL),
        "sound_model":args.clap_dir.map(|_|audio::MODEL),"passes":passes,"stage_failures":errors});
    save(&dir, "index.json", &result)?;
    ensure!(
        errors == 0,
        "some stages reported failures, inspect index.json"
    );
    ensure!(
        result["passes"][0]["catalog"]["counts"]["discovered"] != 0,
        "no supported media"
    );
    Ok(())
}
