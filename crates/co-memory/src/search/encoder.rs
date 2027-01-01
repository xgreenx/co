//! A model of the kind `bert` on candle: its last layer pooled, L2-normalised.

use std::{
    fmt,
    fs,
};

use candle_core::{
    DType,
    Device,
    Tensor,
};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::BertModel;
use tokenizers::{
    Encoding,
    PaddingParams,
    Tokenizer,
    TruncationParams,
};

use super::SearchFiles;
use crate::{
    model::{
        Pooling,
        TOKENIZER,
        WEIGHTS,
    },
    rank::SearchError,
};

/// Texts encoded in one forward pass; the texts are sorted by length first, so a batch pads little.
const BATCH: usize = 32;

/// Where the model runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// The Apple GPU, through Metal.
    Metal,
    /// The CPU, in f32.
    Cpu,
}

impl Backend {
    /// The one of this machine.
    pub const HERE: Backend = match cfg!(target_os = "macos") {
        true => Backend::Metal,
        false => Backend::Cpu,
    };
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
    pooling: Pooling,
    /// Each vector's length.
    width: usize,
}

impl Encoder {
    /// The model of `files` on `backend`, which reads as many word pieces of a text as it has places for.
    pub fn load(files: &SearchFiles, backend: Backend) -> Result<Encoder, SearchError> {
        let device = match backend {
            Backend::Metal => Device::new_metal(0)?,
            Backend::Cpu => Device::Cpu,
        };
        let config = files.config()?;
        let path = files.at.join(WEIGHTS);
        let weights =
            fs::read(&path).map_err(|source| SearchError::file(&path, source))?;
        let model = BertModel::load(
            VarBuilder::from_buffered_safetensors(weights, DType::F32, &device)?,
            &config,
        )?;
        let mut tokenizer = Tokenizer::from_file(files.at.join(TOKENIZER))?;
        tokenizer.with_truncation(Some(TruncationParams {
            max_length: config.max_position_embeddings,
            ..TruncationParams::default()
        }))?;
        tokenizer.with_padding(Some(PaddingParams::default()));
        Ok(Encoder {
            model,
            tokenizer,
            device,
            pooling: files.model.pooling,
            width: config.hidden_size,
        })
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
                vectors[index * self.width..(index + 1) * self.width]
                    .copy_from_slice(row);
            }
        }
        Ok(vectors)
    }

    /// One batch's unit vectors, laid end to end.
    fn forward(&self, texts: Vec<&str>) -> Result<Vec<f32>, SearchError> {
        let rows = texts.len();
        let encodings = self.tokenizer.encode_batch(texts, true)?;
        let pieces = encodings
            .first()
            .map_or(0, |encoding| encoding.get_ids().len());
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
        let pieces = self.model.forward(&ids, &types, Some(&mask))?;
        let mut flat = self
            .pooling
            .of(&pieces, &mask)?
            .to_dtype(DType::F32)?
            .flatten_all()?
            .to_vec1::<f32>()?;
        for row in flat.chunks_mut(self.width) {
            let norm = row.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-12);
            row.iter_mut().for_each(|x| *x /= norm);
        }
        Ok(flat)
    }
}
