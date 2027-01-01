//! Local metadata and thumbnail decoding, independent of the desktop UI.
pub mod audio;
mod decode;
pub mod matching;
pub mod sampling;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::path::{self, Path, PathBuf};
use std::process::Command;

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Image,
    Video,
    Audio,
}

pub fn kind(path: &Path) -> Option<Kind> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "webp" => Some(Kind::Image),
        "mp4" | "mov" => Some(Kind::Video),
        "wav" | "flac" | "mp3" => Some(Kind::Audio),
        _ => None,
    }
}

#[derive(Debug, Serialize)]
pub struct Source {
    /// Temporary local identifier. Renaming a file changes its identity.
    pub source_id: PathBuf,
    pub kind: Kind,
    pub start_ms: i64,
    pub duration_ms: Option<i64>,
    pub video: Option<Video>,
    pub audio_codec: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Video {
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub rotation_deg: i32,
    pub time_base: String,
}

#[derive(Deserialize)]
struct Probe {
    streams: Vec<Stream>,
    format: Format,
}

#[derive(Deserialize)]
struct Format {
    start_time: Option<String>,
    duration: Option<String>,
}

#[derive(Deserialize)]
struct Stream {
    codec_type: String,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    time_base: String,
    disposition: Option<Disposition>,
    #[serde(default)]
    side_data_list: Vec<SideData>,
}

#[derive(Deserialize)]
struct Disposition {
    attached_pic: u8,
}

#[derive(Deserialize)]
struct SideData {
    rotation: Option<i32>,
}

fn millis(seconds: Option<String>) -> Option<i64> {
    let value = seconds?.parse::<f64>().ok()?;
    value.is_finite().then(|| (value * 1000.0).round() as i64)
}

static TOOL_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Configure an optional private tool directory without mutating PATH at runtime.
pub fn set_tool_dir(dir: std::path::PathBuf) {
    let _ = TOOL_DIR.set(dir);
}

// A GUI parent has no console. Prevent a new terminal flashing on each probe or decode.
pub fn media_command(tool: &str) -> Command {
    let local = TOOL_DIR
        .get()
        .map(|dir| dir.join(format!("{tool}{}", std::env::consts::EXE_SUFFIX)))
        .filter(|file| file.is_file());
    let command = Command::new(
        local
            .as_deref()
            .unwrap_or_else(|| std::path::Path::new(tool)),
    );
    #[cfg(windows)]
    let command = {
        use std::os::windows::process::CommandExt;
        let mut hidden = command;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        hidden.creation_flags(CREATE_NO_WINDOW);
        hidden
    };
    command
}

// Restrict input to individual media files. A renamed playlist should never
// cause a scan to fetch a remote stream.
fn local_input(command: &mut Command, file: &Path) {
    // Force single-image readers so a filename containing %03d cannot
    // accidentally select an image sequence.
    if let Some(ext) = file.extension().and_then(|e| e.to_str()) {
        match ext.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" => {
                command.args(["-f", "jpeg_pipe"]);
            }
            "png" => {
                command.args(["-f", "png_pipe"]);
            }
            "webp" => {
                command.args(["-f", "webp_pipe"]);
            }
            _ => {}
        }
    }
    command
        .args([
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            "mov,mp4,m4a,3gp,3g2,mj2,wav,mp3,flac,png_pipe,jpeg_pipe,webp_pipe,webp",
            "-i",
        ])
        .arg(file);
}

pub fn probe(file: &Path) -> Result<Source> {
    let kind = kind(file).context("unsupported file extension")?;
    ensure!(file.is_file(), "expected a regular file");
    let source_id = path::absolute(file)?;
    let mut cmd = media_command("ffprobe");
    cmd.args([
        "-v",
        "error",
        "-of",
        "json",
        "-show_entries",
        concat!(
            "format=start_time,duration:stream=codec_type,codec_name,width,height,time_base:",
            "stream_disposition=attached_pic:stream_side_data=rotation"
        ),
    ]);
    local_input(&mut cmd, &source_id);
    let output = cmd.output().context("cannot run ffprobe, check PATH")?;
    ensure!(
        output.status.success(),
        "ffprobe: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let report: Probe = serde_json::from_slice(&output.stdout).context("invalid ffprobe JSON")?;
    let visual = report.streams.iter().find(|s| {
        s.codec_type == "video" && s.disposition.as_ref().is_none_or(|d| d.attached_pic == 0)
    });
    let video = if let Some(s) = visual {
        Some(Video {
            codec: s.codec_name.clone().context("unknown visual codec")?,
            width: s.width.filter(|w| *w > 0).context("missing width")?,
            height: s.height.filter(|h| *h > 0).context("missing height")?,
            rotation_deg: s
                .side_data_list
                .iter()
                .find_map(|d| d.rotation)
                .unwrap_or(0),
            time_base: s.time_base.clone(),
        })
    } else {
        None
    };
    let audio_codec = report
        .streams
        .iter()
        .find(|s| s.codec_type == "audio")
        .and_then(|s| s.codec_name.clone());
    match kind {
        Kind::Audio => ensure!(audio_codec.is_some(), "missing or unknown audio stream"),
        _ => ensure!(video.is_some(), "missing visual stream"),
    }
    Ok(Source {
        source_id,
        kind,
        video,
        audio_codec,
        start_ms: millis(report.format.start_time).unwrap_or(0),
        duration_ms: millis(report.format.duration),
    })
}

pub struct Frame {
    pub at_ms: u64,
    pub png: Vec<u8>,
}

// showinfo can describe several frames even with -frames:v 1. Read the first
// integer timestamp after settb=AVTB to avoid rounding of long pts_time values.
fn first_pts_us(log: &str) -> Option<u64> {
    log.lines()
        .filter(|line| line.starts_with("[Parsed_showinfo_"))
        .find_map(|line| {
            line.split_once(" pts:")?
                .1
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
}

/// Return the first decoded frame at or after a playback offset.
pub fn frame(source: &Source, at_ms: u64) -> Result<Frame> {
    scaled_frame(source, at_ms, 320)
}

/// Decode a larger frame on demand without changing the indexed thumbnails.
pub fn viewer_frame(source: &Source, at_ms: u64) -> Result<Frame> {
    scaled_frame(source, at_ms, 1280)
}

fn scaled_frame(source: &Source, at_ms: u64, edge: u32) -> Result<Frame> {
    ensure!(source.kind == Kind::Video, "frame requires a video file");
    let seek = format!("{}.{:03}", at_ms / 1000, at_ms % 1000);
    let mut cmd = media_command("ffmpeg");
    cmd.args([
        "-hide_banner",
        "-nostdin",
        "-loglevel",
        "info",
        "-copyts",
        "-start_at_zero",
        "-ss",
        &seek,
    ]);
    local_input(&mut cmd, &source.source_id);
    let output = cmd
        .args([
            "-map",
            "0:V:0",
            "-vf",
            &format!(
                "scale={edge}:{edge}:force_original_aspect_ratio=decrease,settb=AVTB,showinfo"
            ),
            "-frames:v",
            "1",
            "-fps_mode",
            "passthrough",
            "-c:v",
            "png",
            "-f",
            "image2pipe",
            "pipe:1",
        ])
        .output()
        .context("cannot run ffmpeg, check PATH")?;
    let log = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        bail!("ffmpeg: {}", log.trim());
    }
    ensure!(
        output.stdout.starts_with(b"\x89PNG\r\n\x1a\n"),
        "no frame at or after {at_ms} ms"
    );
    let pts = first_pts_us(&log).context("missing FFmpeg presentation time")?;
    let actual = (pts + 500) / 1000;
    ensure!(actual >= at_ms, "unexpected frame before requested offset");
    Ok(Frame {
        at_ms: actual,
        png: output.stdout,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_extensions() {
        for ext in [
            "jpg", "Jpeg", "PNG", "webp", "mov", "MP4", "flac", "WAV", "mp3",
        ] {
            assert!(kind(Path::new(&format!("a.{ext}"))).is_some());
        }
        assert!(kind(Path::new("clip.mp4.bak")).is_none());
    }

    #[test]
    fn first_frame_uses_precise_pts() {
        let log = "metadata pts: 1\n[Parsed_showinfo_1 @ 1] config in time_base: 1/1000000\n[Parsed_showinfo_1 @ 1] n: 0 pts:1234567890 pts_time:1234.57\n[Parsed_showinfo_1 @ 1] n: 1 pts: 1234600000";
        assert_eq!(first_pts_us(log), Some(1234567890));
        assert_eq!(first_pts_us(""), None);
    }
}
