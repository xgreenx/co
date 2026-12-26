//! Reading text: its every line break, its case folding and its common words.

use crate::Refuses;
use regex::Regex;
use std::sync::LazyLock;

use crate::pattern;

/// A place where a reader may start a new line: Unicode's mandatory breaks, `\r\n` as one.
static BREAK: LazyLock<Regex> = pattern!(r"\r\n|[\n\x0b\x0c\r\x{85}\x{2028}\x{2029}]");

/// A text cut wherever a reader may start a new line, for a quote that marks each of its lines: [`str::lines`] knows
/// `\n` and `\r\n` alone, and what follows any other break would stand unmarked.
pub trait EveryLine {
    /// Each line without the break that ends it.
    fn every_line(&self) -> Vec<&str>;
}

impl EveryLine for str {
    fn every_line(&self) -> Vec<&str> {
        let mut lines: Vec<&str> = BREAK.split(self).collect();
        // What follows the last break is a line only where it holds text.
        lines.pop_if(|last| last.is_empty());
        lines
    }
}

/// The most characters of a text the owner reads whole: a longer one is refused where it is written.
pub const LONGEST_TEXT: usize = 400;

/// A text longer than [`LONGEST_TEXT`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "a text of {0} characters: the owner reads at most {LONGEST_TEXT} at once, so say it shorter"
)]
pub struct TooLong(usize);

impl Refuses for TooLong {}

impl TooLong {
    /// Refused when `text` is longer than [`LONGEST_TEXT`].
    pub fn check(text: &str) -> Result<(), TooLong> {
        match text.trim().chars().count() {
            0..=LONGEST_TEXT => Ok(()),
            long => Err(TooLong(long)),
        }
    }
}

/// A text that stands on one line wherever it is shown.
pub trait OneLine {
    /// Whether no reader starts a new line in it, and no terminal reads a command.
    fn is_one_line(&self) -> bool;

    /// Its words on one line, a space between each two. A control character that is no whitespace stays, so the result
    /// may still fail [`OneLine::is_one_line`].
    fn one_line(&self) -> String;
}

impl OneLine for str {
    fn is_one_line(&self) -> bool {
        !self.contains(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    }

    fn one_line(&self) -> String {
        self.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

/// A text that stands in a cell of a markdown table.
pub trait Cell {
    /// Its words on one line, its bars escaped.
    fn cell(&self) -> String;
}

impl Cell for str {
    fn cell(&self) -> String {
        self.one_line().replace('|', "\\|")
    }
}

/// A text shown by its beginning.
pub trait Beginning {
    /// Its first `most` characters, with `…` after them where it goes on.
    fn beginning(&self, most: usize) -> String;

    /// Its first words, `most` characters at most, with `…` after them where it goes on.
    fn first_words(&self, most: usize) -> String;
}

impl Beginning for str {
    fn beginning(&self, most: usize) -> String {
        match self.char_indices().nth(most) {
            Some((end, _)) => format!("{}…", &self[..end]),
            None => self.to_owned(),
        }
    }

    fn first_words(&self, most: usize) -> String {
        let Some((end, next)) = self.char_indices().nth(most) else {
            return self.to_owned();
        };
        let begun = &self[..end];
        let words = match begun.rfind(' ') {
            Some(at) if next != ' ' => &begun[..at],
            _ => begun,
        };
        format!("{}…", words.trim_end())
    }
}

/// A text of hex digits, as a digest or an id is written.
pub trait Hex {
    /// Whether each character is `0` to `9` or `a` to `f`; a capital is none. How many there are, its caller asks.
    fn is_hex(&self) -> bool;
}

impl Hex for str {
    fn is_hex(&self) -> bool {
        self.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    }
}

/// A text whose file may open with a head: the `---` block that names and describes it for a listing.
pub trait Headed {
    /// The text without its head, if it has one, and without the empty lines before its first.
    fn past_head(&self) -> &str;
}

impl Headed for str {
    fn past_head(&self) -> &str {
        self.strip_prefix("---\n")
            .and_then(|rest| rest.split_once("\n---\n"))
            .map_or(self, |(_, body)| body)
            .trim_start_matches('\n')
    }
}

/// English words too common to tell two texts apart, lowercase: the knowledge check's restatements and `co recall`'s
/// words leave them out.
pub const STOPWORDS: &[&str] = &[
    "a", "an", "the", "and", "or", "but", "if", "then", "else", "of", "to", "in", "on",
    "at", "by", "for", "from", "with", "as", "is", "are", "was", "were", "be", "been",
    "being", "it", "its", "this", "that", "these", "those", "there", "here", "which",
    "who", "whom", "whose", "what", "when", "where", "why", "how", "all", "any", "each",
    "every", "both", "either", "neither", "one", "only", "own", "same", "so", "than",
    "too", "very", "can", "will", "just", "do", "does", "did", "done", "has", "have",
    "had", "having", "into", "onto", "over", "under", "per", "via", "about", "after",
    "before", "between", "through", "during", "while", "until", "upon", "also", "more",
    "most", "other", "such", "some", "our", "their", "them", "they", "we", "you", "he",
    "she", "his", "her", "i", "me", "my", "must", "should", "may", "might", "would",
    "could", "shall",
];

/// Unicode's full case folding, so `ſ`, `ﬁ` and `ß` compare as `s`, `fi` and `ss`.
pub trait Fold {
    /// The text folded.
    fn fold(&self) -> String;
}

impl Fold for str {
    fn fold(&self) -> String {
        match self.is_ascii() {
            true => self.to_ascii_lowercase(),
            false => caseless::default_case_fold_str(self),
        }
    }
}

/// `text` with each character that would end its line or not show written out, as in `a\\nb`.
pub fn one_line(text: &str) -> String {
    text.chars()
        .map(|one| match one {
            '\'' | '"' | '\\' => one.to_string(),
            _ => one.escape_debug().to_string(),
        })
        .collect()
}
