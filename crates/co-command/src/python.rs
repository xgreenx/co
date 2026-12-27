//! Text read as Python's `re` reads it, so a pattern written in Python's syntax answers as it does there.
//!
//! Python's `\w` is a letter, a number or `_` (`[\p{L}\p{N}_]`), where `regex` also counts marks and connector
//! punctuation; its `\s` adds the separators `\x1c`-`\x1f` to Unicode's white space; its `\b` is the edge between a
//! `\w` character and any other.

use regex::Regex;

/// Python's `\w`, inside a character class.
const WORD: &str = r"\p{L}\p{N}_";

/// Python's `\s`, inside a character class.
const SPACE: &str = r"\s\x1c-\x1f";

/// A pattern in Python's syntax.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pattern<'a> {
    text: &'a str,
}

impl<'a> Pattern<'a> {
    /// `text`, as `re.compile(text)` takes it.
    pub(crate) fn new(text: &'a str) -> Pattern<'a> {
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
    #[expect(
        clippy::expect_used,
        reason = "only patterns written in this workspace come here"
    )]
    pub(crate) fn plain(self, whole: bool) -> Regex {
        Regex::new(&self.translated(whole)).expect("a valid pattern")
    }
}
