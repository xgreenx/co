//! What each model's tokens cost: every vendor's list prices, and a company's own beside them.

use std::{
    fmt,
    sync::LazyLock,
};

use co_core::{
    Build,
    ConfigError,
};
use indexmap::IndexMap;
use jiff::civil::Date;
use serde::Deserialize;
use sha2::{
    Digest as _,
    Sha256,
};

use crate::tokens::{
    Tokens,
    round4,
};

/// The table in the build folder.
pub const FILE: &str = "prices.toml";

/// The prices that everybody has.
#[expect(
    clippy::expect_used,
    reason = "every test of a price reads the file, which no user can change"
)]
static SHIPPED: LazyLock<Table> = LazyLock::new(|| {
    toml::from_str(include_str!("prices.toml")).expect("the file of this folder reads")
});

/// Why a table of prices is refused.
#[derive(Debug, thiserror::Error)]
pub enum PricesError {
    /// The file does not read.
    #[error(transparent)]
    File(#[from] ConfigError),
    /// A model on a page that no table describes.
    #[error(
        "{FILE}: {model:?} is on the page {page:?}, which no `[page.{page}]` describes"
    )]
    NoPage {
        /// The model.
        model: String,
        /// The page it names.
        page: String,
    },
    /// A model by the name of its window, which nothing looks up.
    #[error(
        "{FILE}: {model:?} names a window: write the row as `[model.{name:?}]`, which counts for every window"
    )]
    Window {
        /// The model as it is written.
        model: String,
        /// The name that is looked up.
        name: String,
    },
    /// A price that nobody can ask.
    #[error(
        "{FILE}: `{key}` of {model:?} is {price}, and a price is a number from zero on"
    )]
    NoPrice {
        /// The model.
        model: String,
        /// The key of its row.
        key: &'static str,
        /// What stands there.
        price: f64,
    },
}

/// A model without a price, where the price is needed to know when a session has cost too much.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "{0} has no price, so nothing would end a session that costs too much: write it into build/{FILE}"
)]
pub struct Unpriced(pub String);

/// The tokens that one session may use at the most.
#[derive(Clone, Copy, Debug)]
pub struct Most {
    /// Those it reads.
    pub input: u64,
    /// Those it writes.
    pub output: u64,
}

/// Where a vendor lists its prices, and the day its cards were read there.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    url: String,
    read: Date,
}

/// A vendor's list price in USD per million tokens.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Card {
    /// Input tokens.
    pub(crate) input: f64,
    /// Tokens written to a cache for five minutes.
    pub(crate) write_5m: f64,
    /// Tokens written to a cache for an hour.
    pub(crate) write_1h: f64,
    /// Tokens read from a cache.
    pub(crate) read: f64,
    /// Output tokens.
    pub(crate) output: f64,
}

impl Card {
    /// Each price with its key.
    fn each(&self) -> [(&'static str, f64); 5] {
        let Card {
            input,
            write_5m,
            write_1h,
            read,
            output,
        } = *self;
        [
            ("input", input),
            ("write_5m", write_5m),
            ("write_1h", write_1h),
            ("read", read),
            ("output", output),
        ]
    }
}

/// The card of a request whose prompt (input, cache writes and reads) is over a limit.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Long {
    /// The tokens of the longest prompt at the model's first card.
    over: u64,
    card: Card,
}

/// What a model's tokens cost.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Model {
    /// The name of the page that lists it.
    page: String,
    card: Card,
    long: Option<Long>,
    /// What a reader of the list has to know of it.
    note: Option<String>,
}

/// A file of prices.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    #[serde(default)]
    page: IndexMap<String, Page>,
    #[serde(default)]
    model: IndexMap<String, Model>,
}

/// Every model's list price. A model not listed counts its tokens at no price, and the sum names it.
///
/// It prints a line for each card, with its page and the day it was read there.
#[derive(Clone, Debug, PartialEq)]
pub struct Prices(Table);

impl Default for Prices {
    /// Those that everybody has.
    fn default() -> Prices {
        Prices(SHIPPED.clone())
    }
}

impl Prices {
    /// Those that everybody has with the ones of [`FILE`] in `build`, whose rows take the place of the shipped ones of
    /// their names.
    pub fn of(build: &Build) -> Result<Prices, PricesError> {
        let mut prices = Prices::default();
        if let Some(own) = build.read_if_there::<Table>(FILE)? {
            prices.0.page.extend(own.page);
            prices.0.model.extend(own.model);
            prices.check()?;
        }
        Ok(prices)
    }

    /// The name by which `model` is listed: without the size of its window at the end, as `[1m]`.
    pub fn name(model: &str) -> &str {
        model.split_once('[').map_or(model, |(name, _)| name)
    }

    /// Refuses a model by the name of its window, one without its page, and a price below zero or none at all.
    fn check(&self) -> Result<(), PricesError> {
        for (model, row) in &self.0.model {
            let name = Prices::name(model);
            if name != model {
                return Err(PricesError::Window {
                    model: model.clone(),
                    name: name.to_owned(),
                });
            }
            if !self.0.page.contains_key(&row.page) {
                return Err(PricesError::NoPage {
                    model: model.clone(),
                    page: row.page.clone(),
                });
            }
            let wrong = row
                .cards()
                .flat_map(|(_, card)| card.each())
                .find(|(_, price)| !price.is_finite() || *price < 0.0);
            if let Some((key, price)) = wrong {
                return Err(PricesError::NoPrice {
                    model: model.clone(),
                    key,
                    price,
                });
            }
        }
        Ok(())
    }

    /// The row of `model`, whatever its window.
    fn row(&self, model: &str) -> Option<&Model> {
        self.0.model.get(Prices::name(model))
    }

    /// Whether `model` has a price.
    pub fn lists(&self, model: &str) -> bool {
        self.row(model).is_some()
    }

    /// The card of a request to `model` with a prompt of `prompt` tokens.
    pub(crate) fn card(&self, model: &str, prompt: u64) -> Option<Card> {
        let row = self.row(model)?;
        let long = row.long.filter(|long| prompt > long.over);
        Some(long.map_or(row.card, |long| long.card))
    }

    /// What `most` costs on `model`, in dollars as claude counts them, which ends a session at them: at the list price where
    /// there is one, else at the company's. None where the model's tokens are free, since a program ends each session that
    /// may cost nothing.
    pub fn most(&self, model: &str, most: Most) -> Result<Option<f64>, Unpriced> {
        if !self.lists(model) {
            return Err(Unpriced(Prices::name(model).to_owned()));
        }
        let listed = Prices::default();
        let prices = match listed.lists(model) {
            true => &listed,
            false => self,
        };
        let Most { input, output } = most;
        let usd = Tokens::counted(input, 0, 0, output)
            .priced(prices, model, 0)
            .usd;
        Ok(Some(round4(usd)).filter(|usd| *usd > 0.0))
    }

    /// A name of what tokens cost by it: that of two tables is the same while every model has the same cards.
    pub(crate) fn digest(&self) -> String {
        let mut digest = Sha256::new();
        for (model, row) in &self.0.model {
            for (over, card) in row.cards() {
                digest.update(format!("{model:?} {over:?} {card:?}\n"));
            }
        }
        hex::encode(digest.finalize())
    }
}

impl Model {
    /// Its cards, each with the prompt it begins after.
    fn cards(&self) -> impl Iterator<Item = (Option<u64>, Card)> {
        let long = self.long.map(|long| (Some(long.over), long.card));
        [(None, self.card)].into_iter().chain(long)
    }
}

impl fmt::Display for Prices {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "USD per million tokens")?;
        writeln!(
            f,
            "{:<37} {:>6} {:>8} {:>8} {:>6} {:>6}  {:<10}  page",
            "model", "input", "write 5m", "write 1h", "read", "output", "read on"
        )?;
        for (model, row) in &self.0.model {
            for (over, card) in row.cards() {
                let name = match over {
                    Some(over) => format!("{model}, prompt over {over}"),
                    None => model.clone(),
                };
                write!(
                    f,
                    "{name:<37} {:>6.3} {:>8.3} {:>8.3} {:>6.3} {:>6.3}",
                    card.input, card.write_5m, card.write_1h, card.read, card.output,
                )?;
                match self.0.page.get(&row.page) {
                    Some(page) => writeln!(f, "  {}  {}", page.read, page.url)?,
                    None => writeln!(f)?,
                }
            }
        }
        for (model, row) in &self.0.model {
            if let Some(note) = &row.note {
                writeln!(f, "{model}: {note}.")?;
            }
        }
        Ok(())
    }
}
