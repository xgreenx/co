//! Keys and passwords by the settings' shapes, found in a long text before anybody reads it, and the words that announce
//! one.

use std::sync::LazyLock;

use co_core::{
    Approvals,
    pattern,
};
use regex::Regex;

/// A line's own marks: its indent, and those of a quote or a table.
const MARKS: [char; 5] = [' ', '\t', '\r', '>', '|'];
/// How many lines a key may be broken over.
const LINES: usize = 4;

/// A turn with one of these may stand beside a secret that has no shape of its own.
static WORDS: LazyLock<Regex> = pattern!(
    r"(?i)\b(?:passphrase|seed phrase|mnemonic|recovery code|one-time code|otp)\b"
);

/// A key's shape in a text. It holds nothing of the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    /// The shape it has, as `approvals.toml` writes it.
    pub shape: String,
    /// The line it stands in or begins in, from 1.
    pub line: usize,
}

impl Key {
    /// The first of `approvals`' credentials in `text` that stands within a line, else the last one broken over up to
    /// [`LINES`] of them: from the end, the first lines to hold all of it are those it begins in.
    pub fn find(text: &str, approvals: &Approvals) -> Option<Key> {
        let at = |(line, text): (usize, &str)| {
            let shape = approvals.note_shape(text)?.to_owned();
            Some(Key {
                shape,
                line: line + 1,
            })
        };
        let lines: Vec<&str> = text.split('\n').collect();
        if let Some(key) = lines.iter().copied().enumerate().find_map(at) {
            return Some(key);
        }
        let bare: Vec<&str> = lines.iter().map(|line| line.trim_matches(MARKS)).collect();
        // Two lines before more: a shape may end at a word's edge, which the line behind the key would take away.
        (2..=LINES).find_map(|many| {
            let joined = bare.windows(many).map(<[&str]>::concat);
            joined
                .enumerate()
                .rev()
                .find_map(|(line, joined)| at((line, joined.as_str())))
        })
    }

    /// Whether `text` holds a word that announces a secret.
    pub(crate) fn announced(text: &str) -> bool {
        WORDS.is_match(text)
    }
}
