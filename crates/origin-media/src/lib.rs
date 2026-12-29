//! Local metadata, independent of the desktop UI.
use anyhow::{Context, Result, ensure};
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
    let mut cmd = Command::new("ffprobe");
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
        s.codec_type == "video" && !s.disposition.as_ref().is_some_and(|d| d.attached_pic != 0)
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
}
