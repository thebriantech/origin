//! Locate a short reference sound in a longer audio or video track.
use anyhow::{Context, Result, ensure};
use rustfft::{FftPlanner, num_complex::Complex64};
use serde::Serialize;
use std::{
    io::{BufReader, Read},
    path::Path,
    process::{Command, Stdio},
};

const RATE: usize = 8000;
const MAX: usize = RATE * 10;
const STEP: usize = RATE * 8;

#[derive(Debug, Serialize)]
pub struct Candidate {
    pub at_ms: u64,
    /// Normalized correlation, not a probability.
    pub score: f64,
}

fn decoder(path: &Path) -> Result<Command> {
    ensure!(path.is_file(), "expected a local media file");
    let mut cmd = super::media_command("ffmpeg");
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-xerror",
        "-copyts",
        "-start_at_zero",
    ]);
    super::local_input(&mut cmd, &std::path::absolute(path)?);
    cmd.args([
        "-map",
        "0:a:0",
        "-ac",
        "1",
        "-af",
        "aresample=8000:async=1:first_pts=0",
        "-ar",
        "8000",
        "-f",
        "f32le",
    ]);
    Ok(cmd)
}

/// Bounded mono excerpt for the unfused CLAP model.
pub fn excerpt(path: &Path, at_ms: u64) -> Result<Vec<f32>> {
    let mut cmd = super::media_command("ffmpeg");
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-ss",
        &format!("{}.{:03}", at_ms / 1000, at_ms % 1000),
    ]);
    super::local_input(&mut cmd, &std::path::absolute(path)?);
    let output = cmd
        .args([
            "-map", "0:a:0", "-t", "10", "-ar", "48000", "-ac", "1", "-f", "f32le", "pipe:1",
        ])
        .output()?;
    ensure!(
        output.status.success() && !output.stdout.is_empty(),
        "cannot extract audio"
    );
    Ok(output
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(f32::from_le_bytes)
        .collect())
}

/// Decode the first audio stream and return the strongest full-length match.
pub fn locate(reference: &Path, track: &Path) -> Result<Option<Candidate>> {
    let input = decoder(reference)?
        .args(["-t", "10.01", "pipe:1"])
        .output()?;
    ensure!(input.status.success(), "cannot decode reference audio");
    let query = samples(&input.stdout)?;
    ensure!(
        (160..=MAX).contains(&query.len()),
        "choose a sound between 20 ms and 10 seconds"
    );
    let mut child = decoder(track)?
        .arg("pipe:1")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("cannot launch ffmpeg")?;
    let result = search(
        BufReader::new(child.stdout.take().context("no audio pipe")?),
        &query,
    );
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    let hit = result?;
    ensure!(status.success(), "cannot decode the first audio track");
    Ok(hit)
}

fn samples(bytes: &[u8]) -> Result<Vec<f64>> {
    ensure!(bytes.len().is_multiple_of(4), "truncated PCM");
    let pcm: Vec<_> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b) as f64)
        .collect();
    ensure!(pcm.iter().all(|v| v.is_finite()), "invalid PCM");
    Ok(pcm)
}

fn search(mut reader: impl Read, query: &[f64]) -> Result<Option<Candidate>> {
    // First differences suppress sustained low-frequency background energy.
    let n = query.len() - 1;
    let size = (n + STEP).next_power_of_two();
    let mut planner = FftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(size);
    let inverse = planner.plan_fft_inverse(size);
    let mut kernel = vec![Complex64::default(); size];
    let mean = (query[n] - query[0]) / n as f64;
    for (v, pair) in kernel.iter_mut().zip(query.windows(2)) {
        v.re = pair[1] - pair[0] - mean;
    }
    let norm = kernel.iter().map(|v| v.norm_sqr()).sum::<f64>().sqrt();
    ensure!(norm > 1e-6, "reference has no usable audio");
    fft.process(&mut kernel);
    let mut best = None;
    let mut offset = 0_u64;
    let mut block = vec![Complex64::default(); size];
    let mut bytes = Vec::with_capacity((n + STEP) * 4);
    loop {
        // Carry n raw samples forward so no candidate is lost at a block edge.
        let needed = (n + STEP) * 4 - bytes.len();
        reader
            .by_ref()
            .take(needed as u64)
            .read_to_end(&mut bytes)?;
        let pcm = samples(&bytes)?;
        if pcm.len() <= n {
            break;
        }
        block.fill(Complex64::default());
        for (v, pair) in block.iter_mut().zip(pcm.windows(2)) {
            v.re = pair[1] - pair[0];
        }
        fft.process(&mut block);
        for (v, k) in block.iter_mut().zip(&kernel) {
            *v *= k.conj();
        }
        inverse.process(&mut block);
        let mut energy = pcm[..=n]
            .windows(2)
            .map(|v| (v[1] - v[0]).powi(2))
            .sum::<f64>();
        for i in 0..pcm.len() - n {
            if i > 0 {
                energy += (pcm[i + n] - pcm[i + n - 1]).powi(2) - (pcm[i] - pcm[i - 1]).powi(2);
            }
            let variance = energy - (pcm[i + n] - pcm[i]).powi(2) / n as f64;
            if variance < 1e-10 {
                continue;
            }
            let score = (block[i].re / (size as f64 * norm * variance.sqrt())).clamp(-1., 1.);
            if score >= 0.35 && best.as_ref().is_none_or(|b: &Candidate| score > b.score) {
                best = Some(Candidate {
                    at_ms: ((offset + i as u64) * 1000 + 4000) / 8000,
                    score,
                });
            }
        }
        if pcm.len() < n + STEP {
            break;
        }
        bytes.drain(..STEP * 4);
        offset += STEP as u64;
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm(x: &[f64]) -> Vec<u8> {
        x.iter().flat_map(|v| (*v as f32).to_le_bytes()).collect()
    }

    #[test]
    fn find_on_edges_and_in_overlap() -> Result<()> {
        let q: Vec<_> = (0..900).map(|i| ((i * i) as f64 * 0.01).sin()).collect();
        for pos in [0, STEP - 101, STEP, STEP * 2 + 17] {
            let mut track = vec![0.; pos];
            track.extend(q.iter().map(|x| 0.05 * x + 0.1));
            let hit = search(pcm(&track).as_slice(), &q)?.unwrap();
            assert_eq!(hit.at_ms, (pos as u64 + 4) / 8);
            assert!(hit.score > 0.999);
        }
        Ok(())
    }

    #[test]
    fn reject_silence_truncation_and_short_tracks() -> Result<()> {
        let mut q = vec![0.; 400];
        assert!(search(&[][..], &q).is_err());
        q[50] = 1.;
        assert!(search(&[0; 2000][..], &q)?.is_none());
        assert!(search(&[0; 100][..], &q)?.is_none());
        assert!(search(&[0; 3][..], &q).is_err());
        Ok(())
    }
}
