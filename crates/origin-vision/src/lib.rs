//! Local SigLIP 2 encoder with CPU fallback. The runtime and model are opt-in assets.
pub mod clap;
pub mod language;
use anyhow::{Context, Result, ensure};
use image::{DynamicImage, ImageDecoder, ImageReader, imageops::FilterType};
use ort::{session::Session, value::Tensor};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::File,
    io::{self, Cursor},
    path::Path,
};
use tokenizers::Tokenizer;

/// Change the revision when either encoder or its preprocessing changes.
pub const MODEL: &str =
    "siglip2-base-224:dedd1e35000301332db9d8d769b3c0f9d5af72ad:int8:rgb-triangle-v1";
pub const DIM: usize = 768;
const SIDE: usize = 224;
const VISION_HASH: &str = "5f2b401c1a4fc095702a5d45348e17ad46c4f87064085365b43c6e8eaa5c0070";
const TEXT_HASH: &str = "3a0603d3a00c05a80a6ded4743c16aaac7b1e62cdcc7e362e7ce418659b96400";
const TOKENIZER_HASH: &str = "cb9140fae3ac5122c972d37adf83e1248471a38147ad76f8215c8872c6fd8322";

fn verify(path: &Path, expected: &str) -> Result<()> {
    let mut file =
        File::open(path).with_context(|| format!("missing model file {}", path.display()))?;
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    ensure!(
        format!("{:x}", hash.finalize()) == expected,
        "wrong model revision or damaged file: {}",
        path.display()
    );
    Ok(())
}

fn default_threads(logical: usize) -> usize {
    (logical / 2).clamp(1, 6)
}

#[test]
fn cpu_budget_leaves_room_for_the_desktop() {
    assert_eq!(default_threads(1), 1);
    assert_eq!(default_threads(8), 4);
    assert_eq!(default_threads(24), 6);
}

// Optional desktop fallbacks. CLI and explicit custom paths retain their defaults.
static DESKTOP: std::sync::OnceLock<(std::path::PathBuf, std::path::PathBuf)> =
    std::sync::OnceLock::new();

pub fn desktop_fallbacks(runtime: std::path::PathBuf, language: std::path::PathBuf) {
    let _ = DESKTOP.set((runtime, language));
}

fn session(path: &Path, expected: &str) -> Result<Session> {
    verify(path, expected)?;
    let runtime = env::var_os("ORT_DYLIB_PATH")
        .or_else(|| DESKTOP.get().map(|(file, _)| file.as_os_str().to_owned()))
        .context("set ORT_DYLIB_PATH to the ONNX Runtime 1.23 CPU library")?;
    let runtime = Path::new(&runtime);
    ensure!(
        runtime.is_absolute() && runtime.is_file(),
        "ORT_DYLIB_PATH must point to an absolute shared library file"
    );
    ort::init_from(runtime)?.commit();
    let preference = env::var("ORIGIN_DEVICE").unwrap_or_else(|_| "auto".into());
    let threads = env::var("ORIGIN_THREADS")
        .ok()
        .map(|s| s.parse::<usize>())
        .transpose()?
        .unwrap_or_else(|| {
            default_threads(std::thread::available_parallelism().map_or(4, usize::from))
        });
    ensure!(
        (1..=32).contains(&threads),
        "ORIGIN_THREADS must be 1 to 32"
    );
    let configure = || {
        Session::builder()?
            .with_intra_threads(threads)
            .map_err(|e| ort::Error::new(e.to_string()))
    };
    let mut base = configure()?;
    use ort::ep::{self, ExecutionProvider};
    for &name in devices(&preference)? {
        let provider: Box<dyn ExecutionProvider> = match name {
            "cuda" => Box::new(ep::CUDA::default()),
            "directml" => Box::new(ep::DirectML::default().with_device_id(0)),
            "openvino" => Box::new(ep::OpenVINO::default().with_device_type("GPU")),
            "coreml" => Box::new(ep::CoreML::default()),
            "rocm" => Box::new(ep::ROCm::default()),
            _ => unreachable!(),
        };
        if !provider.supported_by_platform() || !provider.is_available().unwrap_or(false) {
            continue;
        }
        let mut builder = configure()?;
        if name == "directml" {
            builder = builder
                .with_memory_pattern(false)
                .map_err(|e| anyhow::anyhow!("{e}"))?
                .with_parallel_execution(false)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        if provider.register(&mut builder).is_ok()
            && let Ok(session) = builder.commit_from_file(path)
        {
            eprintln!("Origin ONNX provider enabled: {name}");
            return Ok(session);
        }
    }
    if preference != "cpu" && preference != "auto" {
        eprintln!("Origin: {preference} unavailable, falling back to CPU");
    }
    Ok(base.commit_from_file(path)?)
}

fn devices(pref: &str) -> Result<&'static [&'static str]> {
    Ok(match pref {
        "auto" => &["cuda", "directml", "coreml", "openvino", "rocm"],
        "cpu" => &[],
        "cuda" => &["cuda"],
        "directml" => &["directml"],
        "rocm" => &["rocm"],
        "coreml" => &["coreml"],
        "openvino" => &["openvino"],
        _ => anyhow::bail!("unknown ORIGIN_DEVICE: {pref}"),
    })
}

#[test]
fn explicit_device_selection() {
    assert!(devices("cpu").unwrap().is_empty());
    assert!(devices("auto").unwrap().contains(&"directml"));
    assert_eq!(devices("cuda").unwrap(), ["cuda"]);
    assert!(devices("unsupported").is_err());
}

fn encode<T: ort::value::PrimitiveTensorElementType + std::fmt::Debug>(
    session: &mut Session,
    input: Tensor<T>,
) -> Result<Vec<f32>> {
    let out = session.run(ort::inputs![input])?;
    let (shape, values) = out
        .get("pooler_output")
        .context("missing pooler output")?
        .try_extract_tensor::<f32>()?;
    ensure!(
        **shape == [1, DIM as i64],
        "expected a single 768-dimensional embedding"
    );
    let len = values.iter().map(|x| x * x).sum::<f32>().sqrt();
    ensure!(len.is_finite() && len > 0., "invalid embedding");
    Ok(values.iter().map(|x| x / len).collect())
}

fn pixels(reader: ImageReader<impl io::BufRead + io::Seek>) -> Result<Vec<f32>> {
    let mut decoder = reader.with_guessed_format()?.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let image = image
        .resize_exact(SIDE as u32, SIDE as u32, FilterType::Triangle)
        .into_rgb8();
    // NCHW, RGB, mean = stddev = 0.5.
    let mut data = vec![0.; 3 * SIDE * SIDE];
    for (i, p) in image.pixels().enumerate() {
        for c in 0..3 {
            data[c * SIDE * SIDE + i] = f32::from(p[c]) / 127.5 - 1.;
        }
    }
    Ok(data)
}

pub struct Vision(Session);
impl Vision {
    pub fn load(dir: &Path) -> Result<Self> {
        Ok(Self(session(
            &dir.join("onnx/vision_model_quantized.onnx"),
            VISION_HASH,
        )?))
    }
    fn infer(&mut self, rgb: Vec<f32>) -> Result<Vec<f32>> {
        encode(&mut self.0, Tensor::from_array(([1, 3, SIDE, SIDE], rgb))?)
    }
    pub fn image(&mut self, path: &Path) -> Result<Vec<f32>> {
        self.infer(pixels(ImageReader::open(path)?)?)
    }
    pub fn preview(&mut self, data: &[u8]) -> Result<Vec<f32>> {
        self.infer(pixels(ImageReader::new(Cursor::new(data)))?)
    }
}

pub struct Text {
    model: Session,
    tokenizer: Tokenizer,
}
impl Text {
    pub fn load(dir: &Path) -> Result<Self> {
        let path = dir.join("tokenizer.json");
        verify(&path, TOKENIZER_HASH)?;
        let tokenizer = Tokenizer::from_file(path).map_err(anyhow::Error::from_boxed)?;
        Ok(Self {
            tokenizer,
            model: session(&dir.join("onnx/text_model_quantized.onnx"), TEXT_HASH)?,
        })
    }
    pub fn query(&mut self, prompt: &str) -> Result<Vec<f32>> {
        ensure!(!prompt.trim().is_empty(), "empty text query");
        let tokens = self
            .tokenizer
            .encode(prompt.trim().to_lowercase(), true)
            .map_err(anyhow::Error::from_boxed)?;
        // The pinned tokenizer already appends EOS and pads on the right.
        ensure!(
            tokens.len() == 64,
            "query exceeds the model's 64-token context"
        );
        let ids: Vec<i64> = tokens.get_ids().iter().map(|t| i64::from(*t)).collect();
        encode(&mut self.model, Tensor::from_array(([1, 64], ids))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_planes_use_the_expected_scale() {
        let mut buf = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(3, 4, image::Rgb([255, 0, 128]))
            .write_to(&mut buf, image::ImageFormat::Png)
            .unwrap();
        buf.set_position(0);
        let data = pixels(ImageReader::new(buf)).unwrap();
        assert_eq!(data.len(), 3 * SIDE * SIDE);
        assert_eq!(data[0], 1.);
        assert_eq!(data[SIDE * SIDE], -1.);
        assert!((data[SIDE * SIDE * 2] - 1. / 255.).abs() < 0.00001);
    }

    #[test]
    fn invalid_pack_fails_before_runtime_load() {
        assert!(Vision::load(Path::new("nonexistent-model-dir")).is_err());
    }
}
