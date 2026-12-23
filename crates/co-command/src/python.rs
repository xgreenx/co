//! Text read as Python's `re` and `str` read it, so a pattern written in Python's syntax answers as it does there.
//!
//! Python's `\w` is a letter, a number or `_` (`[\p{L}\p{N}_]`), where `regex` also counts marks and connector
//! punctuation; its `\s` adds the separators `\x1c`-`\x1f` to Unicode's white space; its `\b` is the edge between a
//! `\w` character and any other; its `int()` reads decimal digits of any script.

use std::sync::LazyLock;

use co_core::pattern;
use regex::Regex;

/// Python's `\w`, inside a character class.
const WORD: &str = r"\p{L}\p{N}_";

/// Python's `\s`, inside a character class.
const SPACE: &str = r"\s\x1c-\x1f";

/// A pattern in Python's syntax.
#[derive(Clone, Copy, Debug)]
pub struct Pattern<'a> {
    text: &'a str,
}

impl<'a> Pattern<'a> {
    /// `text`, as `re.compile(text)` takes it.
    pub fn new(text: &'a str) -> Pattern<'a> {
        Pattern { text }
    }

    /// The pattern in `regex`'s syntax: `\w`, `\W`, `\s` and `\S` spelled out as Python reads them, inside a class
    /// too. `whole` anchors it at both ends, as `fullmatch` does.
    fn translated(self, whole: bool) -> String {
        let mut out = String::new();
        if whole {
            out.push_str(r"\A(?:");
        }
        let mut chars = self.text.chars();
        let mut in_class = false;
        while let Some(c) = chars.next() {
            let escaped = (c == '\\').then(|| chars.next()).flatten();
            match (in_class, escaped) {
                (false, Some(e)) => out.push_str(&match e {
                    'w' => format!("[{WORD}]"),
                    'W' => format!("[^{WORD}]"),
                    's' => format!("[{SPACE}]"),
                    'S' => format!("[^{SPACE}]"),
                    other => format!("\\{other}"),
                }),
                (true, Some(e)) => match e {
                    'w' => out.push_str(WORD),
                    's' => out.push_str(SPACE),
                    other => {
                        out.push('\\');
                        out.push(other);
                    }
                },
                (_, None) => {
                    match c {
                        '[' => in_class = true,
                        ']' => in_class = false,
                        _ => {}
                    }
                    out.push(c);
                }
            }
        }
        if whole {
            out.push_str(r")\z");
        }
        out
    }

    /// The pattern for `regex`, which reads it unless it looks around or refers back.
    #[expect(clippy::expect_used, reason = "only patterns written in this workspace come here")]
    pub fn plain(self, whole: bool) -> Regex {
        Regex::new(&self.translated(whole)).expect("a valid pattern")
    }
}

/// Python's `str` methods this crate reads text with.
pub trait PyStr {
    /// `int(self)` of a run of decimal digits (Nd) of any script; None for another character or past `usize`.
    fn py_decimal(&self) -> Option<usize>;
}

impl PyStr for str {
    fn py_decimal(&self) -> Option<usize> {
        if self.is_empty() {
            return None;
        }
        self.chars()
            .try_fold(0usize, |n, c| n.checked_mul(10)?.checked_add(decimal(c)?))
    }
}

/// The value of a decimal digit (Nd) of any script. Unicode encodes each script's decimal digits as ten code points in
/// a row, zero first, so a digit's value is its distance from the start of its run of digits, modulo ten.
fn decimal(c: char) -> Option<usize> {
    static DECIMAL: LazyLock<Regex> = pattern!(r"\A\p{Nd}\z");
    let is_decimal = |c: char| DECIMAL.is_match(c.encode_utf8(&mut [0; 4]));
    if !is_decimal(c) {
        return None;
    }
    let at = u32::from(c);
    let run = (1..=at)
        .take_while(|back| char::from_u32(at - back).is_some_and(is_decimal))
        .count();
    Some(run % 10)
}
