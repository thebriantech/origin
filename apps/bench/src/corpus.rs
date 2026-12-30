//! Controlled encoded media for exercising the real indexing pipeline.
use super::*;
#[derive(clap::Args)]
pub struct Args {
    #[arg(long)]
    out: PathBuf,
    #[arg(long,default_value_t=3,value_parser=clap::value_parser!(u32).range(1..=100000))]
    clips: u32,
    #[arg(long,default_value_t=10,value_parser=clap::value_parser!(u32).range(1..=3600))]
    seconds: u32,
    #[arg(long,default_value_t=24,value_parser=clap::value_parser!(u32).range(1..=120))]
    fps: u32,
    /// Choose 360, 720, 1080 or 2160.
    #[arg(long,default_value="720",value_parser=["360","720","1080","2160"])]
    height: String,
    #[arg(long,default_value="mixed",value_parser=["still","motion","cuts","mixed"])]
    pattern: String,
    #[arg(long,default_value="mpeg4",value_parser=["mpeg4","libx264","libx265"])]
    codec: String,
}

pub fn run(opts: Args) -> Result<()> {
    let dir = create_run(&opts.out, None)?;
    let media = dir.join("media");
    fs::create_dir(&media)?;
    let height = opts.height.parse::<u32>()?;
    let width = height * 16 / 9;
    let mut bytes = 0;
    for id in 0..opts.clips {
        let pattern = if opts.pattern == "mixed" {
            ["still", "motion", "cuts"][(id % 3) as usize]
        } else {
            &opts.pattern
        };
        let hue = id.wrapping_mul(137) % 360;
        let input = format!(
            "testsrc2=size={width}x{height}:rate={}:duration={}",
            opts.fps, opts.seconds
        );
        let filter = match pattern {
            "still" => format!(
                "trim=end_frame=1,hue=h={hue},tpad=stop_mode=clone:stop_duration={},setpts=N/({}*TB)",
                opts.seconds, opts.fps
            ),
            "cuts" => format!("hue=h={hue},negate=enable='mod(floor(t*2),2)'"),
            _ => format!("hue=h={hue}"),
        };
        let path = media.join(format!("{id:06}-{pattern}.mp4"));
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-n",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                &input,
                "-vf",
                &filter,
                "-frames:v",
                &(opts.fps * opts.seconds).to_string(),
                "-an",
                "-threads",
                "2",
                "-c:v",
                &opts.codec,
                "-metadata",
                &format!("comment=origin benchmark clip {id}"),
            ])
            .arg(&path)
            .status()
            .context("FFmpeg is required for corpus generation")?;
        ensure!(
            status.success(),
            "could not encode clip {id}, check available encoders and disk space"
        );
        bytes += path.metadata()?.len();
    }
    let meta = json!({"schema":1,"mode":"encoded-fixture","pattern":opts.pattern,"codec":opts.codec,
        "clips":opts.clips,"fps":opts.fps,"height":height,"seconds_per_clip":opts.seconds,"bytes":bytes});
    save(&dir, "fixture.json", &meta)?;
    println!("{meta}");
    Ok(())
}
