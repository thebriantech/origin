//! CLAP-HTSAT unfused. Audio is mono 48 kHz, ten seconds, 1001 centered windows.
use super::{session, verify};
use anyhow::{Context, Result, ensure};
use ort::{session::Session, value::Tensor};
use rustfft::{FftPlanner, num_complex::Complex32};
use std::{f32::consts::PI, path::Path};
use tokenizers::Tokenizer;
pub const MODEL: &str = "clap-htsat-unfused-c28f2883:slaney-v1";

fn mel(hz: f32) -> f32 {
    if hz < 1000. {
        hz * 0.015
    } else {
        15. + (hz / 1000.).ln() * 27. / 6.4_f32.ln()
    }
}
fn hz(m: f32) -> f32 {
    if m < 15. {
        m / 0.015
    } else {
        1000. * 6.4_f32.powf((m - 15.) / 27.)
    }
}

fn features(pcm: &[f32]) -> Result<Vec<f32>> {
    const N: usize = 480000;
    ensure!(
        !pcm.is_empty()
            && pcm.len() <= N
            && pcm.iter().all(|s| s.is_finite())
            && pcm.iter().any(|x| x.abs() > 1e-7),
        "expected up to 10 seconds of non-silent audio"
    );
    let end = N / pcm.len() * pcm.len();
    let edges: Vec<_> = (0..66)
        .map(|i| hz(mel(50.) + (mel(14000.) - mel(50.)) * i as f32 / 65.))
        .collect();
    let mut bins = vec![Vec::new(); 513];
    for (k, weights) in bins.iter_mut().enumerate() {
        let f = k as f32 * 48000. / 1024.;
        for (band, t) in edges.windows(3).enumerate() {
            let w = ((f - t[0]) / (t[1] - t[0])).min((t[2] - f) / (t[2] - t[1]));
            if w > 0. {
                weights.push((band, 2. * w / (t[2] - t[0])));
            }
        }
    }
    let fft = FftPlanner::new().plan_fft_forward(1024);
    let window: Vec<_> = (0..1024)
        .map(|i| 0.5 - 0.5 * (2. * PI * i as f32 / 1024.).cos())
        .collect();
    let mut buf = vec![Complex32::default(); 1024];
    let mut spec = vec![0f32; 1001 * 64];
    for (frame, bands) in spec.as_chunks_mut::<64>().0.iter_mut().enumerate() {
        for (i, v) in buf.iter_mut().enumerate() {
            let pos = (frame * 480 + i).abs_diff(512);
            let pos = if pos >= N { 2 * N - 2 - pos } else { pos };
            *v = Complex32::new(
                if pos < end {
                    pcm[pos % pcm.len()] * window[i]
                } else {
                    0.
                },
                0.,
            );
        }
        fft.process(&mut buf);
        for (z, weights) in buf.iter().zip(&bins) {
            for &(band, w) in weights {
                bands[band] += z.norm_sqr() * w;
            }
        }
        for x in bands {
            *x = 10. * x.max(1e-10).log10();
        }
    }
    Ok(spec)
}

fn normalize(v: &[f32]) -> Result<Vec<f32>> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    ensure!(
        v.len() == 512 && norm.is_finite() && norm > 0.,
        "invalid CLAP output"
    );
    Ok(v.iter().map(|v| v / norm).collect())
}

pub struct Audio(Session);
impl Audio {
    pub fn load(dir: &Path) -> Result<Self> {
        Ok(Self(session(
            &dir.join("onnx/audio_model.onnx"),
            "a1c2b43c44f71e0fa841a4b86700886c199bf87699ea45632c4d831bc6c88957",
        )?))
    }
    pub fn encode(&mut self, pcm: &[f32]) -> Result<Vec<f32>> {
        let x = Tensor::from_array(([1, 1, 1001, 64], features(pcm)?))?;
        let out = self.0.run(ort::inputs![x])?;
        let (_, data) = out
            .get("audio_embeds")
            .context("missing audio output")?
            .try_extract_tensor::<f32>()?;
        normalize(data)
    }
}

pub fn text(dir: &Path, q: &str) -> Result<Vec<f32>> {
    let tok = dir.join("tokenizer.json");
    verify(
        &tok,
        "dc239041d98de27ffc3975473a1a23e3db4c937b23c138c38bbc66588bd247e5",
    )?;
    let tokens = Tokenizer::from_file(tok)
        .map_err(anyhow::Error::from_boxed)?
        .encode(q, true)
        .map_err(anyhow::Error::from_boxed)?;
    let ids: Vec<i64> = tokens.get_ids().iter().copied().map(i64::from).collect();
    ensure!(ids.len() <= 77, "sound description too long");
    let mut model = session(
        &dir.join("onnx/text_model.onnx"),
        "6df7c51f2d78e236a03f2b816e613d538c815639d13644fe7c2124f439da9648",
    )?;
    let out = model.run(ort::inputs![Tensor::from_array(([1, ids.len()], ids))?])?;
    let (_, data) = out
        .get("text_embeds")
        .context("missing text output")?
        .try_extract_tensor::<f32>()?;
    normalize(data)
}

#[test]
fn clap_frontend_rejects_silence_and_packs_bands() {
    assert!(features(&[0.; 500]).is_err());
    let pcm: Vec<_> = (0..4800)
        .map(|t| (2. * PI * t as f32 / 48.).sin())
        .collect();
    let x = features(&pcm).unwrap();
    assert_eq!(x.len(), 1001 * 64);
    let peak = x[640..704]
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .unwrap()
        .0;
    assert!((15..=20).contains(&peak));
}
