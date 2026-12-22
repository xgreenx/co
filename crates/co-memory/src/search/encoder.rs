//! bge-small-en-v1.5 on candle: the last layer's first token, L2-normalised, from at most 512 word pieces.

use std::fmt;
use std::fs;
use std::path::Path;
use std::str::FromStr;

use candle_core::{DType, Device, IndexOp, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::{BertModel, Config};
use tokenizers::{Encoding, PaddingParams, Tokenizer, TruncationParams};

use super::TOKENIZER;
use crate::rank::SearchError;

/// Texts encoded in one forward pass; the texts are sorted by length first, so a batch pads little.
const BATCH: usize = 32;
/// The most word pieces the model reads of a text.
const PIECES: usize = 512;

/// Where the model runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// The Apple GPU, through Metal.
    Metal,
    /// The CPU, in f32.
    Cpu,
}

/// A backend name that is neither `metal` nor `cpu`.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a backend, metal or cpu: {0:?}")]
pub struct BackendError(String);

impl FromStr for Backend {
    type Err = BackendError;

    fn from_str(text: &str) -> Result<Backend, BackendError> {
        match text {
            "metal" => Ok(Backend::Metal),
            "cpu" => Ok(Backend::Cpu),
            _ => Err(BackendError(text.to_owned())),
        }
    }
}

impl fmt::Display for Backend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Backend::Metal => "metal",
            Backend::Cpu => "cpu",
        })
    }
}

/// The model, its word pieces and the device it runs on.
pub struct Encoder {
    model: BertModel,
    tokenizer: Tokenizer,
    device: Device,
    /// Each vector's length.
    width: usize,
}

impl Encoder {
    /// The model in `folder` (`config.json`, `tokenizer.json`, `model.safetensors`) on `backend`.
    pub fn load(folder: &Path, backend: Backend) -> Result<Encoder, SearchError> {
        let device = match backend {
            Backend::Metal => Device::new_metal(0)?,
            Backend::Cpu => Device::Cpu,
        };
        let path = folder.join("config.json");
        let text = fs::read_to_string(&path).map_err(|source| SearchError::file(&path, source))?;
        let config = serde_json::from_str::<Config>(&text).map_err(|source| SearchError::line(&path, 1, source))?;
        let path = folder.join("model.safetensors");
        let weights = fs::read(&path).map_err(|source| SearchError::file(&path, source))?;
        let model = BertModel::load(
            VarBuilder::from_buffered_safetensors(weights, DType::F32, &device)?,
            &config,
        )?;
        let mut tokenizer = Tokenizer::from_file(folder.join(TOKENIZER))?;
        tokenizer.with_truncation(Some(TruncationParams {
            max_length: PIECES,
            ..TruncationParams::default()
        }))?;
        tokenizer.with_padding(Some(PaddingParams::default()));
        Ok(Encoder {
            model,
            tokenizer,
            device,
            width: config.hidden_size,
        })
    }

    /// The word pieces with no truncation or padding.
    pub fn pieces(&self) -> Result<Tokenizer, SearchError> {
        let mut pieces = self.tokenizer.clone();
        pieces.with_padding(None).with_truncation(None)?;
        Ok(pieces)
    }

    /// Each vector's length.
    pub fn width(&self) -> usize {
        self.width
    }

    /// One unit vector per text, in order, laid end to end.
    pub fn encode(&self, texts: &[&str]) -> Result<Vec<f32>, SearchError> {
        let mut order = (0..texts.len()).collect::<Vec<_>>();
        order.sort_by_key(|&index| texts[index].chars().count());
        let mut vectors = vec![0.0_f32; texts.len() * self.width];
        for part in order.chunks(BATCH) {
            let batch = part.iter().map(|&index| texts[index]).collect::<Vec<_>>();
            let found = self.forward(batch)?;
            for (row, &index) in found.chunks(self.width).zip(part) {
                vectors[index * self.width..(index + 1) * self.width].copy_from_slice(row);
            }
        }
        Ok(vectors)
    }

    /// One batch's unit vectors, laid end to end.
    fn forward(&self, texts: Vec<&str>) -> Result<Vec<f32>, SearchError> {
        let rows = texts.len();
        let encodings = self.tokenizer.encode_batch(texts, true)?;
        let pieces = encodings.first().map_or(0, |encoding| encoding.get_ids().len());
        let column = |get: fn(&Encoding) -> &[u32]| {
            let flat = encodings
                .iter()
                .flat_map(|encoding| get(encoding).iter().copied())
                .collect::<Vec<_>>();
            Tensor::from_vec(flat, (rows, pieces), &self.device)
        };
        let ids = column(Encoding::get_ids)?;
        let types = column(Encoding::get_type_ids)?;
        let mask = column(Encoding::get_attention_mask)?;
        let first = self.model.forward(&ids, &types, Some(&mask))?.i((.., 0))?;
        let mut flat = first.to_dtype(DType::F32)?.flatten_all()?.to_vec1::<f32>()?;
        for row in flat.chunks_mut(self.width) {
            let norm = row.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-12);
            row.iter_mut().for_each(|x| *x /= norm);
        }
        Ok(flat)
    }
}
