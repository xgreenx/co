//! The stamp of a checkout's `.claude/settings.json`: a sum of the file that stands in its own `env`, so each session
//! carries the one of the settings it runs with.

use std::{
    fmt,
    sync::LazyLock,
};

use co_core::pattern;
use regex::Regex;
use sha2::{
    Digest as _,
    Sha256,
};

/// The variable that holds it.
pub const VARIABLE: &str = "CO_SETTINGS";
/// How many bytes of the sum it has.
const BYTES: usize = 8;
/// The variable with its value, as the file writes it.
static ENTRY: LazyLock<Regex> = pattern!(r#"("CO_SETTINGS"\s*:\s*")([^"\\]*)(")"#);

/// The stamp of one text of the settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp(String);

impl Stamp {
    /// The one that fits `text`, whatever stamp stands in it.
    pub fn of(text: &str) -> Stamp {
        let sum = Sha256::digest(ENTRY.replace(text, "${1}${3}").as_bytes());
        Stamp(hex::encode(&sum[..BYTES]))
    }

    /// The one that stands in `text`; none where its `env` has no place for one.
    pub fn in_text(text: &str) -> Option<Stamp> {
        ENTRY.captures(text).map(|entry| Stamp(entry[2].to_owned()))
    }

    /// `text` with this one in its place, all else as it was; none where it has no place for one.
    pub fn put(&self, text: &str) -> Option<String> {
        let entry = ENTRY.captures(text)?.get(2)?;
        let (before, after) = (&text[..entry.start()], &text[entry.end()..]);
        Some(format!("{before}{self}{after}"))
    }
}

impl fmt::Display for Stamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
