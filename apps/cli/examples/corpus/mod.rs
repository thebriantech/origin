use anyhow::{Context, Result, ensure};
use std::{fs, path::Path, process::Command};

fn make(root: &Path, args: &[&str], output: &str) -> Result<()> {
    let result = Command::new("ffmpeg")
        .current_dir(root)
        .args(["-v", "error", "-nostdin", "-n"])
        .args(args)
        .arg(output)
        .output()
        .context("cannot run ffmpeg")?;
    ensure!(
        result.status.success(),
        "{output}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(())
}

pub fn generate(root: &Path) -> Result<()> {
    fs::create_dir(root).context("choose a new output directory")?;
    fs::create_dir(root.join("gallery"))?;
    fs::create_dir(root.join("queries"))?;
    // Playback frame times are 0, 100, ..., 900, 1200, 1500, 1800 ms.
    // The left patch turns blue on the first frame after the 900 ms frame.
    make(
        root,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=160x90:r=10:d=2,drawbox=x=0:y=0:w=60:h=90:c=red:t=fill,drawbox=x=0:y=0:w=60:h=90:c=blue:t=fill:enable='gte(t,1)'",
            "-vf",
            "select='lt(n,10)+not(mod(n,3))'",
            "-fps_mode",
            "vfr",
            "-c:v",
            "mpeg4",
            "-bf",
            "0",
            "-output_ts_offset",
            "5",
        ],
        "gallery/01.mp4",
    )?;
    make(
        root,
        &[
            "-f",
            "lavfi",
            "-i",
            "smptebars=s=160x90:r=10:d=1",
            "-c:v",
            "mpeg4",
        ],
        "bars.mp4",
    )?;
    make(
        root,
        &[
            "-display_rotation:v:0",
            "90",
            "-i",
            "bars.mp4",
            "-c",
            "copy",
        ],
        "gallery/02.mov",
    )?;
    make(
        root,
        &["-f", "lavfi", "-i", "testsrc=s=200x120", "-frames:v", "1"],
        "gallery/03.png",
    )?;
    make(
        root,
        &[
            "-f",
            "lavfi",
            "-i",
            "anoisesrc=seed=42:duration=0.25:sample_rate=48000",
            "-c:a",
            "pcm_s16le",
        ],
        "gallery/04.wav",
    )?;
    make(
        root,
        &["-i", "gallery/03.png", "-vf", "crop=100:100:40:10"],
        "queries/crop.png",
    )?;
    // Extract by known ordinal so the fixture does not depend on the seek code.
    make(
        root,
        &[
            "-i",
            "gallery/01.mp4",
            "-vf",
            "select='eq(n,10)'",
            "-frames:v",
            "1",
        ],
        "queries/frame.png",
    )?;
    make(
        root,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=magenta:s=160x90",
            "-frames:v",
            "1",
        ],
        "queries/absent.png",
    )?;
    make(
        root,
        &["-i", "gallery/04.wav", "-t", "0.12"],
        "queries/sample.wav",
    )?;
    fs::write(root.join("queries.jsonl"), include_str!("queries.jsonl"))?;
    Ok(())
}
