//! Tokens and what they cost: every figure is the tokens times the vendor's API list price.

use std::{
    collections::BTreeSet,
    fmt,
};

use jiff::civil::{
    Date,
    date,
};
use serde::{
    Deserialize,
    Serialize,
};

/// A vendor's list price in USD per million tokens: input, 5-minute cache write, 1-hour cache write, cache read,
/// output.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Card {
    input: f64,
    minutes: f64,
    hour: f64,
    read: f64,
    output: f64,
}

/// Where a vendor lists its prices, and the day its cards were read there.
#[derive(Clone, Copy, Debug)]
struct Page {
    url: &'static str,
    read: Date,
}

const ANTHROPIC: Page = Page {
    url: "https://platform.claude.com/docs/en/about-claude/pricing",
    read: date(2026, 12, 22),
};
const MOONSHOT: Page = Page {
    url: "https://platform.kimi.ai/docs/pricing",
    read: date(2026, 12, 13),
};
const GOOGLE: Page = Page {
    url: "https://ai.google.dev/gemini-api/docs/pricing",
    read: date(2026, 12, 13),
};
const OPENAI: Page = Page {
    url: "https://developers.openai.com/api/docs/pricing",
    read: date(2026, 12, 14),
};

/// Each model's card and the page that lists it. Kimi Code's `k3.1-pro` is at `kimi-k3.1-pro`'s; Gemini 4 Neon's holds
/// whatever the thinking level, its caching implicit and its writes free. GPT-6.3 Astra's is the short-context card (up
/// to 272K input tokens), its 30-minute and 12-hour cache writes in the two write places: its launcher sums a turn's
/// requests, so no request's prompt length is known to apply the long-context card. A model not listed counts its
/// tokens at no price, and the sum names it.
const PRICES: &[(&str, Page, Card)] = &[
    (
        "claude-opus-5-6",
        ANTHROPIC,
        Card {
            input: 4.00,
            minutes: 5.00,
            hour: 8.00,
            read: 0.20,
            output: 20.00,
        },
    ),
    (
        "claude-opus-5-5",
        ANTHROPIC,
        Card {
            input: 4.00,
            minutes: 5.00,
            hour: 8.00,
            read: 0.20,
            output: 20.00,
        },
    ),
    (
        "claude-opus-5",
        ANTHROPIC,
        Card {
            input: 5.00,
            minutes: 6.25,
            hour: 10.00,
            read: 0.50,
            output: 25.00,
        },
    ),
    (
        "claude-opus-4-8",
        ANTHROPIC,
        Card {
            input: 5.00,
            minutes: 6.25,
            hour: 10.00,
            read: 0.50,
            output: 25.00,
        },
    ),
    (
        "claude-sonnet-5-6",
        ANTHROPIC,
        Card {
            input: 2.00,
            minutes: 2.50,
            hour: 4.00,
            read: 0.10,
            output: 10.00,
        },
    ),
    (
        "claude-sonnet-5-5",
        ANTHROPIC,
        Card {
            input: 2.00,
            minutes: 2.50,
            hour: 4.00,
            read: 0.10,
            output: 10.00,
        },
    ),
    (
        "claude-sonnet-5",
        ANTHROPIC,
        Card {
            input: 2.00,
            minutes: 2.50,
            hour: 4.00,
            read: 0.20,
            output: 10.00,
        },
    ),
    (
        "claude-haiku-5-5",
        ANTHROPIC,
        Card {
            input: 0.10,
            minutes: 0.125,
            hour: 0.20,
            read: 0.01,
            output: 0.50,
        },
    ),
    (
        "claude-fable-5-2",
        ANTHROPIC,
        Card {
            input: 8.00,
            minutes: 10.00,
            hour: 16.00,
            read: 0.20,
            output: 40.00,
        },
    ),
    (
        "claude-fable-5-1",
        ANTHROPIC,
        Card {
            input: 10.00,
            minutes: 12.50,
            hour: 20.00,
            read: 0.25,
            output: 50.00,
        },
    ),
    (
        "claude-fable-5",
        ANTHROPIC,
        Card {
            input: 10.00,
            minutes: 12.50,
            hour: 20.00,
            read: 1.00,
            output: 50.00,
        },
    ),
    (
        "kimi-code/k3.1-pro",
        MOONSHOT,
        Card {
            input: 2.00,
            minutes: 2.00,
            hour: 4.00,
            read: 0.20,
            output: 10.00,
        },
    ),
    (
        "gemini-4-neon-high",
        GOOGLE,
        Card {
            input: 3.00,
            minutes: 0.00,
            hour: 0.00,
            read: 0.15,
            output: 15.00,
        },
    ),
    (
        "gpt-6.3-astra",
        OPENAI,
        Card {
            input: 8.00,
            minutes: 10.00,
            hour: 20.00,
            read: 0.40,
            output: 40.00,
        },
    ),
];

/// A model with a second card: a request whose prompt (input, cache writes and reads) passes the limit is priced at
/// it whole.
const LONG_PROMPT: &[(&str, u64, Card)] = &[(
    "claude-haiku-5-5",
    100_000,
    Card {
        input: 0.50,
        minutes: 0.625,
        hour: 1.00,
        read: 0.05,
        output: 2.50,
    },
)];

/// Every model's list price, a line each, with its page and the day it was read there; a second card has its own line.
pub struct PriceList;

impl PriceList {
    /// Whether it lists `model`.
    pub fn lists(model: &str) -> bool {
        PRICES.iter().any(|(name, ..)| *name == model)
    }
}

impl fmt::Display for PriceList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "USD per million tokens")?;
        writeln!(
            f,
            "{:<37} {:>6} {:>8} {:>8} {:>6} {:>6}  {:<10}  page",
            "model", "input", "write 5m", "write 1h", "read", "output", "read on"
        )?;
        for (model, page, card) in PRICES {
            let mut line = |name: &str, card: &Card| {
                writeln!(
                    f,
                    "{name:<37} {:>6.3} {:>8.3} {:>8.3} {:>6.3} {:>6.3}  {}  {}",
                    card.input,
                    card.minutes,
                    card.hour,
                    card.read,
                    card.output,
                    page.read,
                    page.url
                )
            };
            line(model, card)?;
            for (_, limit, long) in
                LONG_PROMPT.iter().filter(|(name, _, _)| name == model)
            {
                line(&format!("{model}, prompt over {limit}"), long)?;
            }
        }
        writeln!(
            f,
            "gpt-6.3-astra: prompts up to 272K tokens; its cache writes last 30 minutes and 12 hours."
        )
    }
}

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

    /// The tokens priced at `model`'s list price, `hour` of the cache writes at the one-hour rate; a model no card
    /// lists is named instead, when it used any.
    pub fn priced(mut self, model: &str, hour: u64) -> Tokens {
        let prompt = self.input + self.cache_write + self.cache_read;
        let long = LONG_PROMPT
            .iter()
            .find(|(name, limit, _)| *name == model && prompt > *limit)
            .map(|(_, _, card)| *card);
        let card = long.or_else(|| {
            PRICES
                .iter()
                .find(|(name, _, _)| *name == model)
                .map(|(_, _, card)| *card)
        });
        if let Some(card) = card {
            let minutes = self.cache_write.saturating_sub(hour);
            let spent = self.input as f64 * card.input
                + minutes as f64 * card.minutes
                + hour as f64 * card.hour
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
    /// The request's tokens, priced at `model`'s card.
    pub fn tokens(&self, model: &str) -> Tokens {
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
        .priced(model, hour)
    }
}
