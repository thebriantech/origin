//! Decode one video in presentation order without seeking per sample.
use anyhow::{Context, Result, ensure};
use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::Stdio,
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

pub(crate) struct Pixels {
    pub us: u64,
    pub width: u16,
    pub height: u16,
    pub rgb: Vec<u8>,
}

fn consume(
    mut input: impl BufRead,
    times: Receiver<(u64, u64)>,
    mut visit: impl FnMut(&Pixels) -> Result<()>,
) -> Result<u64> {
    let mut frame = Pixels {
        us: 0,
        width: 0,
        height: 0,
        rgb: Vec::new(),
    };
    let mut count = 0;
    let mut line = String::new();
    loop {
        // PPM frames are self-delimiting even if the input changes dimensions.
        line.clear();
        if input.read_line(&mut line)? == 0 {
            break;
        }
        ensure!(line == "P6\n", "unexpected FFmpeg image format");
        line.clear();
        input.read_line(&mut line)?;
        let mut parts = line.split_whitespace();
        frame.width = parts.next().context("missing width")?.parse()?;
        frame.height = parts.next().context("missing height")?.parse()?;
        ensure!(
            (1..=224).contains(&frame.width) && (1..=224).contains(&frame.height),
            "invalid thumbnail dimensions"
        );
        let mut max = [0; 4];
        input.read_exact(&mut max)?;
        ensure!(&max == b"255\n", "expected 8-bit RGB");
        frame
            .rgb
            .resize(usize::from(frame.width) * usize::from(frame.height) * 3, 0);
        input.read_exact(&mut frame.rgb)?;
        let (n, us) = times
            .recv_timeout(Duration::from_secs(5))
            .context("missing presentation timestamp")?;
        ensure!(n == count && us >= frame.us, "out-of-order FFmpeg output");
        frame.us = us;
        visit(&frame)?;
        count += 1;
    }
    ensure!(times.recv().is_err(), "frame and timestamp counts differ");
    Ok(count)
}

pub(crate) fn decode(path: &Path, visit: impl FnMut(&Pixels) -> Result<()>) -> Result<u64> {
    stream(path, None, visit)
}

/// Seek once. Keep original presentation timestamps, even for VFR inputs.
/// Apply the time and rate limits before resizing or transporting pixels.
pub(crate) fn window(
    path: &Path,
    center_us: u64,
    visit: impl FnMut(&Pixels) -> Result<()>,
) -> Result<u64> {
    stream(path, Some(center_us), visit)
}

fn decode_threads(logical: usize, seeking: bool) -> usize {
    if seeking {
        2
    } else {
        (logical / 2).clamp(1, 6)
    }
}

fn stream(
    path: &Path,
    center_us: Option<u64>,
    visit: impl FnMut(&Pixels) -> Result<()>,
) -> Result<u64> {
    let threads = decode_threads(
        thread::available_parallelism().map_or(4, usize::from),
        center_us.is_some(),
    );
    let mut cmd = super::media_command("ffmpeg");
    cmd.args([
        "-hide_banner",
        "-nostdin",
        "-nostats",
        "-xerror",
        "-loglevel",
        "info",
        "-copyts",
        "-start_at_zero",
        "-threads",
        &threads.to_string(),
        "-filter_threads",
        "1",
    ]);
    let mut filters = String::new();
    if let Some(center) = center_us {
        let start = center.saturating_sub(8_000_000);
        let end = center.saturating_add(8_000_001);
        cmd.args([
            "-ss",
            &format!("{}.{:06}", start / 1_000_000, start % 1_000_000),
        ]);
        filters = format!(
            "settb=AVTB,trim=start_pts={start}:end_pts={end},select='isnan(prev_selected_t)+gte(t-prev_selected_t,0.099)',"
        );
    }
    filters.push_str("scale=224:224:force_original_aspect_ratio=decrease,format=rgb24,settb=AVTB,showinfo=checksum=0");
    super::local_input(&mut cmd, &std::path::absolute(path)?);
    let mut child = cmd
        .args([
            "-map",
            "0:V:0",
            "-vf",
            &filters,
            "-fps_mode",
            "passthrough",
            "-threads",
            "1",
            "-c:v",
            "ppm",
            "-f",
            "image2pipe",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("cannot start ffmpeg")?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    // Keep diagnostics draining while stdout is blocked. Pair frame indices
    // with integer microseconds, never derive timestamps from nominal FPS.
    let (send, times) = mpsc::sync_channel(32);
    let reader = thread::spawn(move || {
        let mut last = String::new();
        for bytes in BufReader::new(stderr).split(b'\n') {
            let Ok(bytes) = bytes else { break };
            let line = String::from_utf8_lossy(&bytes);
            if let Some(us) = super::first_pts_us(&line) {
                if let Some(n) = line
                    .split_once(" n:")
                    .and_then(|(_, s)| s.split_whitespace().next()?.parse().ok())
                    && send.send((n, us)).is_err()
                {
                    break;
                }
            } else if !line.starts_with("[Parsed_showinfo_") {
                last = line.chars().take(400).collect();
            }
        }
        last
    });
    let decoded = consume(BufReader::new(stdout), times, visit);
    if decoded.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    let diagnostic = reader
        .join()
        .map_err(|_| anyhow::anyhow!("timestamp reader failed"))?;
    let count = decoded?;
    ensure!(
        status.success() && count > 0,
        "FFmpeg failed or returned no frames: {diagnostic}"
    );
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_decode_parallelism() {
        assert_eq!(decode_threads(1, false), 1);
        assert_eq!(decode_threads(8, false), 4);
        assert_eq!(decode_threads(24, false), 6);
        assert_eq!(decode_threads(24, true), 2);
    }

    #[test]
    fn seek_window_preserves_playback_clock() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let file = tmp.path().join("offset.mp4");
        ensure!(
            std::process::Command::new("ffmpeg")
                .args([
                    "-loglevel",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=96x64:rate=4:duration=21",
                    "-output_ts_offset",
                    "5"
                ])
                .arg(&file)
                .status()?
                .success(),
            "fixture"
        );
        let mut times = Vec::new();
        window(&file, 10_000_000, |f| {
            times.push(f.us);
            Ok(())
        })?;
        assert_eq!(times, (8..=72).map(|i| i * 250_000).collect::<Vec<_>>());
        Ok(())
    }
}
