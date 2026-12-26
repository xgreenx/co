//! The words of a source file: names, numbers, texts and signs, without its comments.

/// What a comment near the top of a generated file says, in small letters.
const GENERATED: [&str; 3] = ["@generated", "do not edit", "code generated"];
/// How many lines from its top that stands in.
const TOP: usize = 10;
/// How a line of a comment begins.
const COMMENT: [&str; 3] = ["//", "/*", "*"];
/// The longest text in bytes that a person writes; a longer one is a program's.
pub(crate) const LONGEST: usize = 1024 * 1024;

/// A language whose files are cut into words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Tongue {
    /// Rust.
    Rust,
    /// TypeScript and JavaScript.
    Script,
    /// Solidity.
    Solidity,
}

/// A word with its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Word<'t> {
    /// Its text; a text in quotes with them.
    pub(crate) text: &'t str,
    /// The line it begins in, from 1.
    pub(crate) line: usize,
}

impl Tongue {
    /// How many of [`Tongue::ENDINGS`] stand before those of [`Tongue::Script`].
    pub(crate) const COMPILED: usize = 2;
    /// How the names of the files end that are cut, those of [`Tongue::Script`] last.
    pub(crate) const ENDINGS: &[&str] = &[
        ".rs", ".sol", ".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs",
    ];

    /// That of the file at `path`; none for one that is not cut.
    pub(crate) fn of(path: &str) -> Option<Tongue> {
        let ending = Tongue::ENDINGS
            .iter()
            .find(|ending| path.ends_with(*ending))?;
        Some(match *ending {
            ".rs" => Tongue::Rust,
            ".sol" => Tongue::Solidity,
            _ => Tongue::Script,
        })
    }

    /// Whether a program made `text`, by what it says of itself or by its length.
    pub(crate) fn is_made(text: &str) -> bool {
        let comments = text
            .lines()
            .take(TOP)
            .map(str::trim_start)
            .filter(|line| COMMENT.iter().any(|sign| line.starts_with(sign)));
        let mut said = comments.map(str::to_lowercase);
        text.len() > LONGEST
            || said.any(|line| GENERATED.iter().any(|mark| line.contains(mark)))
    }

    /// The words of `text`. One that the language would not take is cut all the same, and the same way each time.
    pub(crate) fn words(self, text: &str) -> Vec<Word<'_>> {
        let (mut words, mut rest, mut line) = (Vec::new(), text, 1);
        while let Some(first) = rest.chars().next() {
            let (length, counts) = if first.is_whitespace() {
                (first.len_utf8(), false)
            } else if let Some(length) = self.comment(rest) {
                (length, false)
            } else {
                let length = self.quoted(rest, first).unwrap_or_else(|| {
                    let named = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
                    match named(first) {
                        true => rest.find(|c| !named(c)).unwrap_or(rest.len()),
                        false => first.len_utf8(),
                    }
                });
                (length, true)
            };
            let (text, after) = rest.split_at(length);
            if counts {
                words.push(Word { text, line });
            }
            line += text.matches('\n').count();
            rest = after;
        }
        words
    }

    /// How long the comment is that `text` begins with. In Rust one may stand in another.
    fn comment(self, text: &str) -> Option<usize> {
        if text.starts_with("//") {
            return Some(text.find('\n').unwrap_or(text.len()));
        }
        let body = text.strip_prefix("/*")?;
        if self != Tongue::Rust {
            return Some(body.find("*/").map_or(text.len(), |end| end + 4));
        }
        let (mut deep, mut at) = (1_usize, 2);
        while deep > 0 {
            let rest = text.get(at..)?;
            let (Some(end), start) = (rest.find("*/"), rest.find("/*")) else {
                return Some(text.len());
            };
            match start.filter(|start| *start < end) {
                Some(start) => (deep, at) = (deep + 1, at + start + 2),
                None => (deep, at) = (deep - 1, at + end + 2),
            }
        }
        Some(at)
    }

    /// How long the text in quotes is that `text` begins with, `first` being its first character. One in single or double
    /// quotes ends with its line, but for Rust's: so a quote inside a regular expression takes no more than that line.
    fn quoted(self, text: &str, first: char) -> Option<usize> {
        if self == Tongue::Rust {
            if let Some(length) = Tongue::raw(text) {
                return Some(length);
            }
            if first == '\'' {
                // `'a'` and `'\n'` are characters, `'a` is a lifetime.
                let mut inner = text.chars().skip(1);
                let (one, two) = (inner.next()?, inner.next());
                return match (one, two) {
                    ('\\', _) => Tongue::closed(text, first, true),
                    (one, Some('\'')) => Some(one.len_utf8() + 2),
                    _ => None,
                };
            }
        }
        match (self, first) {
            (_, '"') => Tongue::closed(text, first, self == Tongue::Rust),
            (Tongue::Script | Tongue::Solidity, '\'') => {
                Tongue::closed(text, first, false)
            }
            (Tongue::Script, '`') => Tongue::closed(text, first, true),
            _ => None,
        }
    }

    /// How long the text is that `text` begins with and that ends at the next `quote` without a `\` before it, or with
    /// its line where it is not `long`.
    fn closed(text: &str, quote: char, long: bool) -> Option<usize> {
        let mut escaped = false;
        for (at, one) in text.char_indices().skip(1) {
            match one {
                '\n' if !long => return Some(at),
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                _ if one == quote => return Some(at + one.len_utf8()),
                _ => {}
            }
        }
        Some(text.len())
    }

    /// How long the raw text is that `text` begins with, such as `r#"…"#` or `br"…"`.
    fn raw(text: &str) -> Option<usize> {
        let body = text.strip_prefix("br").or_else(|| text.strip_prefix('r'))?;
        let opened = body.trim_start_matches('#');
        let marks = "#".repeat(body.len() - opened.len());
        let inner = opened.strip_prefix('"')?;
        let end = format!("\"{marks}");
        let start = text.len() - inner.len();
        Some(
            inner
                .find(&end)
                .map_or(text.len(), |at| start + at + end.len()),
        )
    }
}
