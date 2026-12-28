//! The model whose vectors the search compares.

use std::{
    fmt,
    sync::LazyLock,
};

use candle_core::{
    IndexOp as _,
    Tensor,
};
use co_core::Sha;
use serde::Deserialize;

/// The files of a model that the search reads.
pub(crate) const FILES: [&str; 3] = [CONFIG, TOKENIZER, WEIGHTS];
/// What the model is.
pub(crate) const CONFIG: &str = "config.json";
/// Its tokenizer.
pub(crate) const TOKENIZER: &str = "tokenizer.json";
/// Its weights.
pub(crate) const WEIGHTS: &str = "model.safetensors";
/// Where the models' folders stand, under the home's `.cache`.
pub(crate) const FOLDER: &str = "co/memory/models";

/// The model of a company that names none.
#[expect(
    clippy::expect_used,
    reason = "every test of the search's settings reads the file, which no user can change"
)]
static SHIPPED: LazyLock<Model> = LazyLock::new(|| {
    toml::from_str(include_str!("model.toml")).expect("the file of this folder reads")
});

/// How a text's vector is made of those of its word pieces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pooling {
    /// It is that of the first piece.
    #[default]
    First,
    /// It is the mean of all.
    Mean,
}

impl Pooling {
    /// The direction of each text's vector. `pieces` holds the vectors of its word pieces, by text and place, and `mask` is
    /// one where a text has a piece.
    pub fn of(self, pieces: &Tensor, mask: &Tensor) -> candle_core::Result<Tensor> {
        match self {
            Pooling::First => pieces.i((.., 0)),
            // The sum points where the mean does.
            Pooling::Mean => pieces
                .broadcast_mul(&mask.to_dtype(pieces.dtype())?.unsqueeze(2)?)?
                .sum(1),
        }
    }
}

/// A repository of Hugging Face, `<owner>/<name>`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
struct ModelRepo {
    owner: String,
    name: String,
}

/// A text that names no repository of Hugging Face.
#[derive(Debug, thiserror::Error)]
#[error(
    "{0:?} is no `<owner>/<name>` of letters, digits, `.`, `_` and `-`, each part beginning with a letter or a digit"
)]
struct NoModelRepo(String);

impl TryFrom<String> for ModelRepo {
    type Error = NoModelRepo;

    fn try_from(text: String) -> Result<ModelRepo, NoModelRepo> {
        let is_plain = |part: &str| {
            part.starts_with(|c: char| c.is_ascii_alphanumeric())
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
        };
        match text.split_once('/') {
            Some((owner, name)) if is_plain(owner) && is_plain(name) => Ok(ModelRepo {
                owner: owner.to_owned(),
                name: name.to_owned(),
            }),
            _ => Err(NoModelRepo(text)),
        }
    }
}

/// `[model]` of `memory.toml`: a model of the kind `bert`, as Hugging Face has it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    repository: ModelRepo,
    revision: Sha,
    #[serde(default)]
    pub(crate) pooling: Pooling,
}

impl Default for Model {
    /// The one of a company that names none.
    fn default() -> Model {
        SHIPPED.clone()
    }
}

impl fmt::Display for Model {
    /// Its folder's name, with the first eight characters of the revision.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}-{:.8}",
            self.repository.name,
            self.revision.to_string()
        )
    }
}

impl Model {
    /// The command that brings its files where [`crate::SearchFiles::of`] finds them.
    pub fn fetch(&self) -> String {
        let ModelRepo { owner, name } = &self.repository;
        format!(
            "curl -fL --create-dirs --remote-name-all --output-dir ~/.cache/{FOLDER}/{self} \
             'https://huggingface.co/{owner}/{name}/resolve/{}/{{{}}}'",
            self.revision,
            FILES.join(",")
        )
    }
}
