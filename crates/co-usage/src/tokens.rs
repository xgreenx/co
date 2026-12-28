//! Tokens and what they cost: every figure is the tokens times the vendor's API list price.

use std::collections::BTreeSet;

use serde::{
    Deserialize,
    Serialize,
};

use crate::prices::Prices;

/// A request's or a sum of requests' tokens, and what they cost.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Tokens {
    /// Input tokens not read from or written to a cache.
    pub input: u64,
    /// Tokens written to a cache.
    pub cache_write: u64,
    /// Tokens read from a cache.
    pub cache_read: u64,
    /// Output tokens.
    pub output: u64,
    /// Their cost in USD at the model's list price.
    pub usd: f64,
    /// The models whose tokens the cost leaves out: no card lists them.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub unpriced: BTreeSet<String>,
}

impl Tokens {
    /// The counts, at no price yet.
    pub fn counted(input: u64, cache_write: u64, cache_read: u64, output: u64) -> Tokens {
        Tokens {
            input,
            cache_write,
            cache_read,
            output,
            ..Tokens::default()
        }
    }

    /// The tokens priced at `model`'s card in `prices`, `hour` of the cache writes at the one-hour rate; a model no card
    /// lists is named instead, when it used any.
    pub fn priced(mut self, prices: &Prices, model: &str, hour: u64) -> Tokens {
        let prompt = self.input + self.cache_write + self.cache_read;
        if let Some(card) = prices.card(model, prompt) {
            let minutes = self.cache_write.saturating_sub(hour);
            let spent = self.input as f64 * card.input
                + minutes as f64 * card.write_5m
                + hour as f64 * card.write_1h
                + self.cache_read as f64 * card.read
                + self.output as f64 * card.output;
            self.usd = spent / 1e6;
        } else if prompt + self.output > 0 {
            self.unpriced.insert(model.to_owned());
        }
        self
    }

    /// Adds `share` of `other`: each count rounded half to even, as Python's `round` does, and the models it leaves
    /// out of its cost.
    pub fn add(&mut self, other: &Tokens, share: f64) {
        let part = |count: u64| (count as f64 * share).round_ties_even() as u64;
        self.input += part(other.input);
        self.cache_write += part(other.cache_write);
        self.cache_read += part(other.cache_read);
        self.output += part(other.output);
        self.usd += other.usd * share;
        self.unpriced.extend(other.unpriced.iter().cloned());
    }

    /// Whether it counts no token and no cost.
    pub fn is_zero(&self) -> bool {
        *self == Tokens::default()
    }

    /// The tokens with their cost rounded to four places, as the document prints them.
    pub fn plain(self) -> Tokens {
        Tokens {
            usd: round4(self.usd),
            ..self
        }
    }
}

/// `usd` rounded to four places.
pub fn round4(usd: f64) -> f64 {
    (usd * 1e4).round_ties_even() / 1e4
}

/// A Claude request's `message.usage`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ClaudeUsage {
    #[serde(default)]
    input_tokens: Option<u64>,
    #[serde(default)]
    cache_creation_input_tokens: Option<u64>,
    #[serde(default)]
    cache_read_input_tokens: Option<u64>,
    #[serde(default)]
    output_tokens: Option<u64>,
    #[serde(default)]
    cache_creation: Option<CacheCreation>,
}

/// How a request's cache writes split by lifetime.
#[derive(Clone, Debug, Default, Deserialize)]
struct CacheCreation {
    #[serde(default)]
    ephemeral_1h_input_tokens: Option<u64>,
}

impl ClaudeUsage {
    /// The request's tokens, priced at `model`'s card in `prices`.
    pub fn tokens(&self, prices: &Prices, model: &str) -> Tokens {
        let hour = self
            .cache_creation
            .as_ref()
            .and_then(|c| c.ephemeral_1h_input_tokens)
            .unwrap_or_default();
        Tokens::counted(
            self.input_tokens.unwrap_or_default(),
            self.cache_creation_input_tokens.unwrap_or_default(),
            self.cache_read_input_tokens.unwrap_or_default(),
            self.output_tokens.unwrap_or_default(),
        )
        .priced(prices, model, hour)
    }
}
