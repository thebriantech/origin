//! Multilingual text vectors, kept separate from the visual and sound spaces.
use super::{session, verify};
use anyhow::{Result, ensure};
use ort::{session::Session, value::Tensor};
use std::path::PathBuf;
use tokenizers::Tokenizer;

pub const MODEL: &str =
    "clip-multilingual:58edf8cada9e398793dca955574a48cbb7f18be2:avx2:mean-dense-v1";
pub fn directory() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("ORIGIN_LANGUAGE_DIR") {
        return Ok(p.into());
    }
    let local = std::env::current_exe()?.with_file_name("multilingual");
    if !local.is_dir()
        && let Some((_, managed)) = super::DESKTOP.get()
    {
        return Ok(managed.clone());
    }
    Ok(local)
}

pub struct Encoder {
    session: Session,
    tokens: Tokenizer,
    weights: Vec<f32>,
}

impl Encoder {
    pub fn load() -> Result<Self> {
        let dir = directory()?;
        let tok = dir.join("tokenizer.json");
        verify(
            &tok,
            "5b4e1a8171c81dfd666ae40265b9530c6e0b3d53923fe8ac493dcc84229adf81",
        )?;
        let mut tokens = Tokenizer::from_file(tok).map_err(anyhow::Error::from_boxed)?;
        tokens
            .with_truncation(Some(tokenizers::TruncationParams {
                max_length: 128,
                ..Default::default()
            }))
            .map_err(anyhow::Error::from_boxed)?;
        let file = dir.join("2_Dense/model.safetensors");
        verify(
            &file,
            "d12568dc7300970a4d3dbb49068ad16cd89b99840b74b026f8e48071e9414f74",
        )?;
        // This pinned file has a 112-byte header followed by one 512 x 768 F32 tensor.
        let bytes = std::fs::read(&file)?;
        ensure!(
            bytes.len() == 120 + 512 * 768 * 4,
            "invalid projection length"
        );
        let weights = bytes[120..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|x| f32::from_le_bytes(*x))
            .collect();
        let session = session(
            &dir.join("onnx/model_quint8_avx2.onnx"),
            "fbc8fbeaa5237d96bd1bf430057c70d34de8334a463e933a5faa305f6caeed9c",
        )?;
        Ok(Self {
            tokens,
            session,
            weights,
        })
    }

    pub fn encode(&mut self, line: &str) -> Result<Vec<f32>> {
        let tokens = self
            .tokens
            .encode(line, true)
            .map_err(anyhow::Error::from_boxed)?;
        let input = |x: &[u32]| {
            Tensor::from_array((
                [1, x.len()],
                x.iter().map(|v| i64::from(*v)).collect::<Vec<_>>(),
            ))
        };
        let ids = input(tokens.get_ids())?;
        let mask = input(tokens.get_attention_mask())?;
        let out = if self.session.inputs().len() == 3 {
            self.session.run(ort::inputs!["input_ids"=>ids,"attention_mask"=>mask,"token_type_ids"=>input(tokens.get_type_ids())?])?
        } else {
            self.session
                .run(ort::inputs!["input_ids"=>ids,"attention_mask"=>mask])?
        };
        let (_, values) = out[0].try_extract_tensor::<f32>()?;
        ensure!(
            values.len() == tokens.len() * 768,
            "unexpected language model shape"
        );
        let mut pooled = [0f32; 768];
        // Dividing by the token count cancels out in the final normalization.
        for (x, m) in values
            .as_chunks::<768>()
            .0
            .iter()
            .zip(tokens.get_attention_mask())
        {
            if *m != 0 {
                for (dst, v) in pooled.iter_mut().zip(x) {
                    *dst += v
                }
            }
        }
        let mut vec: Vec<f32> = self
            .weights
            .as_chunks::<768>()
            .0
            .iter()
            .map(|row| row.iter().zip(&pooled).map(|(a, b)| a * b).sum())
            .collect();
        let norm = vec.iter().map(|x| x * x).sum::<f32>().sqrt();
        ensure!(norm.is_finite() && norm > 0., "invalid language vector");
        for v in &mut vec {
            *v /= norm
        }
        Ok(vec)
    }
}

pub fn lazy() -> impl FnMut(&str) -> Result<Vec<f32>> {
    let mut model = None;
    move |line| {
        if model.is_none() {
            model = Some(Encoder::load()?)
        }
        model.as_mut().unwrap().encode(line)
    }
}

#[test]
#[ignore = "requires the pinned local model pack and runtime"]
fn english_vietnamese_retrieval() -> Result<()> {
    let mut model = Encoder::load()?;
    let en = [
        "A red car crosses the bridge",
        "A dog is sleeping under a tree",
        "A chef is preparing dinner",
        "A ship at sea",
    ];
    let vi = [
        "Một chiếc xe màu đỏ đi qua cầu",
        "Một chú chó đang ngủ dưới gốc cây",
        "Đầu bếp đang chuẩn bị bữa tối",
        "Một con tàu trên biển",
    ];
    let mut vectors = Vec::new();
    for line in en.into_iter().chain(vi) {
        vectors.push(model.encode(line)?);
    }
    for (i, q) in vectors.iter().enumerate() {
        let gallery = if i < 4 { &vectors[4..] } else { &vectors[..4] };
        let scores: Vec<f32> = gallery
            .iter()
            .map(|g| g.iter().zip(q).map(|(a, b)| a * b).sum())
            .collect();
        let best = scores
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        assert_eq!(best, i % 4, "{scores:?}");
    }
    Ok(())
}
