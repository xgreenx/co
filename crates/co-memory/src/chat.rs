//! One question to a Claude model, and its answer within the question's JSON schema.

use std::fmt;
use std::str::FromStr;
use std::sync::LazyLock;

use co_core::RunError;
use regex::Regex;

static MODEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^claude-[a-z0-9][a-z0-9.-]*$").expect("a valid pattern"));

/// A Claude model's id, `claude-opus-5-6`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Model(String);

impl Model {
    /// The id as `claude --model` takes it.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Not a Claude model's id.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a Claude model id: {0:?}")]
pub struct ModelError(String);

impl FromStr for Model {
    type Err = ModelError;

    fn from_str(text: &str) -> Result<Model, ModelError> {
        if MODEL.is_match(text) {
            Ok(Model(text.to_owned()))
        } else {
            Err(ModelError(text.to_owned()))
        }
    }
}

impl fmt::Display for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One question to a Claude model.
#[derive(Clone, Copy, Debug)]
pub struct ClaudeAsk<'a> {
    /// The model.
    pub model: &'a Model,
    /// The whole input.
    pub text: &'a str,
    /// The JSON schema its answer must take.
    pub schema: &'static str,
}

/// A Claude model's answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClaudeAnswer {
    /// Its structured output, the schema's object as JSON text; none when it gave none.
    pub output: Option<String>,
    /// What it cost, in dollars at list prices.
    pub usd: f64,
}

/// A Claude model's answer to one question, with no session of its own.
pub trait ClaudeRun {
    /// The model's answer to one question.
    fn run(&self, ask: &ClaudeAsk<'_>) -> Result<ClaudeAnswer, ChatError>;
}

/// A model that gave no answer.
#[derive(Debug, thiserror::Error)]
pub enum ChatError {
    /// `claude -p` did not run to an answer.
    #[error(transparent)]
    Run(#[from] RunError),
    /// The answer is not what its question asks.
    #[error("the model's answer is not {what}: {source}")]
    Answer {
        /// What it should have been.
        what: &'static str,
        /// Why it is not.
        source: serde_json::Error,
    },
    /// The model reported an error of its own.
    #[error("the model reported: {0}")]
    Model(String),
}
