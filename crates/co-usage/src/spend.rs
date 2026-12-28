//! What a member in another vendor's CLI spent as its launcher or the CLI's own store counted it.

use std::{
    collections::BTreeMap,
    fs,
    io,
    path::Path,
};

use co_core::{
    CliTokens,
    IfThere as _,
};
use co_sys::PlainFile as _;
use jiff::{
    Timestamp,
    civil::Date,
};
use serde::{
    Deserialize,
    Serialize,
};
use serde_json::value::RawValue;

use crate::{
    json::object,
    prices::Prices,
    tokens::Tokens,
};

/// The largest whole number a float holds exactly: a count past it is no count a launcher wrote.
const EXACT: u64 = 1 << 53;

/// The file in a launcher's folder that holds a line for each turn.
pub(crate) const SPENDS: &str = "usage.jsonl";

/// A turn as its launcher writes it, one line of `usage.jsonl`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TurnLine {
    /// When the turn ended.
    pub at: Timestamp,
    /// The model it ran on.
    pub model: String,
    /// The messages it was summoned for.
    pub asked: Vec<String>,
    /// What it used, by the CLI's own count.
    #[serde(flatten)]
    pub tokens: CliTokens,
}

impl TurnLine {
    /// Adds the turn to the file of the launcher whose folder is `folder`.
    pub fn add_to(&self, folder: &Path) -> io::Result<()> {
        folder.join(SPENDS).append_line(serde_json::to_vec(self)?)
    }
}

/// One turn a launcher's `usage.jsonl` records: when it ended, the messages it was summoned for, and its summed tokens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spend {
    /// When the turn ended; none when the launcher wrote no time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Timestamp>,
    /// The messages it was summoned for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asked: Vec<String>,
    /// Its tokens, priced.
    pub tokens: Tokens,
}

/// One line of a launcher's `usage.jsonl`, each field read on its own.
#[derive(Deserialize)]
struct Line<'a> {
    #[serde(default, borrow)]
    at: Option<&'a RawValue>,
    #[serde(default, borrow)]
    model: Option<&'a RawValue>,
    #[serde(default, borrow)]
    asked: Option<Vec<&'a RawValue>>,
    #[serde(default, borrow)]
    input: Option<&'a RawValue>,
    #[serde(default, borrow)]
    cache_read: Option<&'a RawValue>,
    #[serde(default, borrow)]
    output: Option<&'a RawValue>,
}

impl Line<'_> {
    /// Its counts; none when one is no count a launcher writes, a whole number below 2^53. A missing or null one is 0.
    fn tokens(&self) -> Option<Tokens> {
        let count = |raw: Option<&RawValue>| match raw
            .filter(|raw| !matches!(raw.get().trim(), "null" | "0" | "false"))
        {
            None => Some(0),
            Some(raw) => serde_json::from_str::<u64>(raw.get())
                .ok()
                .filter(|n| *n < EXACT),
        };
        Some(Tokens::counted(
            count(self.input)?,
            0,
            count(self.cache_read)?,
            count(self.output)?,
        ))
    }
}

impl Spend {
    /// The turn a line records; none for a line of another shape, which counts nothing.
    pub fn of(line: &[u8], prices: &Prices) -> Option<Spend> {
        let line: Line<'_> = object(line)?;
        let at: String = serde_json::from_str(line.at?.get()).ok()?;
        let at = at.parse().ok();
        let model: String = serde_json::from_str(line.model?.get()).ok()?;
        let tokens = line.tokens()?;
        let asked = line
            .asked
            .unwrap_or_default()
            .into_iter()
            .map(|message| serde_json::from_str::<String>(message.get()).ok())
            .collect::<Option<Vec<String>>>()?;
        Some(Spend {
            at,
            asked,
            tokens: tokens.priced(prices, &model, 0),
        })
    }
}

/// A member's tokens on one UTC day up to `until`, as it counted them from its CLI's own store.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Counted {
    /// The member's key.
    pub member: String,
    /// The UTC day.
    pub day: Date,
    /// Where the count ends: the next midnight for a whole day.
    pub until: Timestamp,
    /// The model it ran.
    pub model: String,
    /// Input tokens.
    pub input: u64,
    /// Cache reads.
    pub cache_read: u64,
    /// Output tokens.
    pub output: u64,
    /// Requests.
    pub calls: u64,
}

impl Counted {
    /// Its tokens, priced by `prices`.
    pub(crate) fn tokens(&self, prices: &Prices) -> Tokens {
        Tokens::counted(self.input, 0, self.cache_read, self.output).priced(
            prices,
            &self.model,
            0,
        )
    }

    /// The rows of `path` by member; none when the file is not there, and a line of no row's shape counts nothing.
    pub(crate) fn read(path: &Path) -> BTreeMap<String, Vec<Counted>> {
        let mut found: BTreeMap<String, Vec<Counted>> = BTreeMap::new();
        let text = match fs::read(path).if_there() {
            Ok(Some(text)) => text,
            Ok(None) => return found,
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "co usage: no counted history");
                return found;
            }
        };
        for line in text.split(|byte| *byte == b'\n') {
            if let Some(row) = object::<Counted>(line) {
                found.entry(row.member.clone()).or_default().push(row);
            }
        }
        found
    }
}
