//! Reading text as the Python co reads it: its line boundaries, whitespace, printable characters and case folding.

use regex::Regex;
use std::sync::LazyLock;

/// Python's `str.splitlines`: every line boundary it knows, `\r\n` as one.
pub trait PyLines {
    /// Each line with the boundary that ends it, empty for the last line without one.
    fn lines_with_ends(&self) -> Vec<(&str, &str)>;

    /// Each line without its boundary.
    fn py_lines(&self) -> Vec<&str> {
        self.lines_with_ends().into_iter().map(|(line, _)| line).collect()
    }
}

impl PyLines for str {
    fn lines_with_ends(&self) -> Vec<(&str, &str)> {
        let mut found = Vec::new();
        let mut start = 0;
        let mut chars = self.char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            let end = match c {
                '\r' if chars.peek().is_some_and(|&(_, next)| next == '\n') => {
                    chars.next();
                    at + 2
                }
                '\n' | '\r' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                    at + c.len_utf8()
                }
                _ => continue,
            };
            found.push((&self[start..at], &self[at..end]));
            start = end;
        }
        if start < self.len() {
            found.push((&self[start..], ""));
        }
        found
    }
}

/// A letter, digit or `_`, as a regex's `\w` reads one.
pub(crate) fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// English words too common to tell two texts apart, lowercase: the knowledge check's restatements and `co recall`'s
/// words leave them out.
pub const STOPWORDS: &[&str] = &[
    "a", "an", "the", "and", "or", "but", "if", "then", "else", "of", "to", "in", "on", "at", "by", "for", "from",
    "with", "as", "is", "are", "was", "were", "be", "been", "being", "it", "its", "this", "that", "these", "those",
    "there", "here", "which", "who", "whom", "whose", "what", "when", "where", "why", "how", "all", "any", "each",
    "every", "both", "either", "neither", "one", "only", "own", "same", "so", "than", "too", "very", "can", "will",
    "just", "do", "does", "did", "done", "has", "have", "had", "having", "into", "onto", "over", "under", "per", "via",
    "about", "after", "before", "between", "through", "during", "while", "until", "upon", "also", "more", "most",
    "other", "such", "some", "our", "their", "them", "they", "we", "you", "he", "she", "his", "her", "i", "me", "my",
    "must", "should", "may", "might", "would", "could", "shall",
];

/// Python's `str.casefold()`: full Unicode case folding, so `ſ`, `ﬁ` and `ß` compare as `s`, `fi` and `ss`.
pub trait Fold {
    /// The text folded.
    fn fold(&self) -> String;
}

impl Fold for str {
    fn fold(&self) -> String {
        caseless::default_case_fold_str(self)
    }
}

/// The characters Python does not print: every "Other" (control, format, private use, unassigned) and every
/// "Separator" but the space.
static UNPRINTABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{C}\p{Z}&&[^ ]]").expect("the category pattern compiles"));

/// A text cut at Python's whitespace: Unicode's, and the ASCII file, group, record and unit separators.
pub trait PythonText {
    /// The text without the whitespace around it, as `str.strip()` cuts it.
    fn trim_python(&self) -> &str;

    /// The words between runs of whitespace, as `str.split()` gives them.
    fn words(&self) -> impl Iterator<Item = &str>;

    /// The words joined by one space, as `" ".join(text.split())` gives them.
    fn spaced(&self) -> String {
        self.words().collect::<Vec<_>>().join(" ")
    }

    /// Whether `str.isprintable()` holds for the whole text, read in one pass.
    fn printable(&self) -> bool;

    /// The text as Python's `repr()` spells it: in single quotes, or double ones when it holds a single quote and no
    /// double one; the quote and backslash escaped, tab, newline and return by name, and every other character
    /// `str.isprintable()` refuses by its code point.
    fn repr(&self) -> String;
}

impl PythonText for str {
    fn trim_python(&self) -> &str {
        self.trim_matches(|c: char| c.python_space())
    }

    fn words(&self) -> impl Iterator<Item = &str> {
        self.split(|c: char| c.python_space()).filter(|word| !word.is_empty())
    }

    fn printable(&self) -> bool {
        !UNPRINTABLE.is_match(self)
    }

    fn repr(&self) -> String {
        let quote = if self.contains('\'') && !self.contains('"') {
            '"'
        } else {
            '\''
        };
        let mut spelt = String::with_capacity(self.len() + 2);
        spelt.push(quote);
        for c in self.chars() {
            match c {
                '\\' => spelt.push_str("\\\\"),
                '\t' => spelt.push_str("\\t"),
                '\n' => spelt.push_str("\\n"),
                '\r' => spelt.push_str("\\r"),
                c if c == quote => {
                    spelt.push('\\');
                    spelt.push(c);
                }
                c if c.printable() => spelt.push(c),
                c if u32::from(c) < 0x100 => spelt.push_str(&format!("\\x{:02x}", u32::from(c))),
                c if u32::from(c) < 0x10000 => spelt.push_str(&format!("\\u{:04x}", u32::from(c))),
                c => spelt.push_str(&format!("\\U{:08x}", u32::from(c))),
            }
        }
        spelt.push(quote);
        spelt
    }
}

/// A character as Python classes it.
pub trait PythonChar {
    /// Whether `str.isspace()` holds for it.
    fn python_space(self) -> bool;

    /// Whether `str.isprintable()` holds for it.
    fn printable(self) -> bool;
}

impl PythonChar for char {
    fn python_space(self) -> bool {
        self.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&self)
    }

    fn printable(self) -> bool {
        PythonText::printable(&*self.encode_utf8(&mut [0; 4]))
    }
}
