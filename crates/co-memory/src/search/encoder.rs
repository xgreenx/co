//! bge-small-en-v1.5 on candle: the last layer's first token, L2-normalised, from at most 512 word pieces.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use candle_core::{DType, Device, IndexOp, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::{BertModel, Config};
use co_core::Whole as _;
use tokenizers::{Encoding, PaddingParams, Tokenizer, TruncationParams};

use super::{TOKENIZER, WIDTH};
use crate::rank::SearchError;

/// Texts encoded in one forward pass; the texts are sorted by length first, so a batch pads little.
const BATCH: usize = 32;
/// The most word pieces the model reads of a text.
const PIECES: usize = 512;

/// Gives texts their vectors.
pub trait Encodes {
    /// One unit vector of [`WIDTH`] numbers per text, in order, laid end to end.
    fn encode(&self, texts: &[&str]) -> Result<Vec<f32>, SearchError>;
}

/// The model of a folder, loaded at the first text and kept.
pub struct KeptEncoder {
    folder: PathBuf,
    loaded: Mutex<Option<Encoder>>,
}

impl KeptEncoder {
    /// The model in `folder`, not loaded yet.
    pub fn of(folder: PathBuf) -> KeptEncoder {
        KeptEncoder {
            folder,
            loaded: Mutex::default(),
        }
    }
}

impl Encodes for KeptEncoder {
    /// One call at a time: each takes every core there is. A load that failed is tried again at the next call.
    fn encode(&self, texts: &[&str]) -> Result<Vec<f32>, SearchError> {
        let mut loaded = self.loaded.lock().whole();
        let encoder = match &mut *loaded {
            Some(encoder) => encoder,
            none => none.insert(Encoder::load(&self.folder)?),
        };
        encoder.encode(texts)
    }
}

/// The model and its word pieces.
struct Encoder {
    model: BertModel,
    tokenizer: Tokenizer,
}

impl Encoder {
    /// The model in `folder` (`config.json`, `tokenizer.json`, `model.safetensors`).
    fn load(folder: &Path) -> Result<Encoder, SearchError> {
        let path = folder.join("config.json");
        let text = fs::read_to_string(&path).map_err(|source| SearchError::file(&path, source))?;
        let config = serde_json::from_str::<Config>(&text).map_err(|source| SearchError::line(&path, 1, source))?;
        let path = folder.join("model.safetensors");
        let weights = fs::read(&path).map_err(|source| SearchError::file(&path, source))?;
        let model = BertModel::load(
            VarBuilder::from_buffered_safetensors(weights, DType::F32, &Device::Cpu)?,
            &config,
        )?;
        let mut tokenizer = Tokenizer::from_file(folder.join(TOKENIZER))?;
        tokenizer.with_truncation(Some(TruncationParams {
            max_length: PIECES,
            ..TruncationParams::default()
        }))?;
        tokenizer.with_padding(Some(PaddingParams::default()));
        Ok(Encoder { model, tokenizer })
    }

    /// As [`Encodes::encode`].
    fn encode(&self, texts: &[&str]) -> Result<Vec<f32>, SearchError> {
        let mut order = (0..texts.len()).collect::<Vec<_>>();
        order.sort_by_key(|&index| texts[index].chars().count());
        let mut vectors = vec![0.0_f32; texts.len() * WIDTH];
        for part in order.chunks(BATCH) {
            let batch = part.iter().map(|&index| texts[index]).collect::<Vec<_>>();
            let found = self.forward(batch)?;
            for (row, &index) in found.chunks(WIDTH).zip(part) {
                vectors[index * WIDTH..(index + 1) * WIDTH].copy_from_slice(row);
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
            Tensor::from_vec(flat, (rows, pieces), &Device::Cpu)
        };
        let ids = column(Encoding::get_ids)?;
        let types = column(Encoding::get_type_ids)?;
        let mask = column(Encoding::get_attention_mask)?;
        let first = self.model.forward(&ids, &types, Some(&mask))?.i((.., 0))?;
        let mut flat = first.to_dtype(DType::F32)?.flatten_all()?.to_vec1::<f32>()?;
        for row in flat.chunks_mut(WIDTH) {
            let norm = row.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-12);
            row.iter_mut().for_each(|x| *x /= norm);
        }
        Ok(flat)
    }
}
