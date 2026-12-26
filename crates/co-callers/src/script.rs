//! JavaScript and TypeScript as text: which lines define a name or bring one in, and where strings and comments stand.

use co_core::{
    pattern,
    regex::Regex,
};
use std::{
    collections::BTreeSet,
    ops::Range,
    sync::LazyLock,
};

/// A definition at the top of a file: one further in belongs to the function around it.
static ITEM: LazyLock<Regex> = pattern!(
    r"^(?:export )?(?:default )?(?:declare )?(?:(?:async )?function\*? ?|const |let |var |(?:abstract )?(class|interface|type|enum) )([\w$]+)"
);
/// What brings names of another file in, or hands them on.
static IMPORT: LazyLock<Regex> = pattern!(
    r#"(?m)^(?:import\b(?:[^'"();]*?\bfrom)?\s*|export\s*(?:\*|(?:type )?\{[^}]*\})[^'"]*?\bfrom\s*)['"][^'"\n]*['"]|/\*\* @import [^\n]*"#
);

/// Whether `file` holds JavaScript or TypeScript.
pub(crate) fn is_script(file: &str) -> bool {
    let ending = file.rsplit_once('.').map_or("", |(_, ending)| ending);
    matches!(
        ending,
        "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts"
    )
}

/// The name that `line` defines, and whether that is a type.
pub(crate) fn defines(line: &str) -> Option<(&str, bool)> {
    let found = ITEM.captures(line)?;
    Some((found.get(2)?.as_str(), found.get(1).is_some()))
}

/// The last of `lines` that belongs to the definition on the line `at`, both from 0: what follows it at the margin, but for
/// a bracket that closes, begins another.
pub(crate) fn last(lines: &[&str], at: usize) -> usize {
    let more = lines.iter().skip(at + 1).take_while(|line| {
        line.trim().is_empty() || line.starts_with([' ', '\t', '}', ')', ']'])
    });
    let blank = more.clone().collect::<Vec<_>>();
    let blank = blank
        .iter()
        .rev()
        .take_while(|line| line.trim().is_empty())
        .count();
    at + more.count() - blank
}

/// The lines of `text`, from 1, that bring names in: nothing runs there.
pub(crate) fn imports(text: &str) -> BTreeSet<u32> {
    let line = |at: usize| {
        text.get(..at)
            .map_or(0, |before| before.matches('\n').count())
            + 1
    };
    let lines = IMPORT
        .find_iter(text)
        .flat_map(|found| line(found.start())..=line(found.end()));
    lines.filter_map(|line| u32::try_from(line).ok()).collect()
}

/// What stands in a text beside its code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Aside {
    /// A string or a template.
    Words,
    /// A comment, or a pattern.
    Other,
}

/// An element of a page, as JSX opens it.
pub(crate) struct Element {
    /// Each attribute by its name, with its value: a string or what stands in braces.
    pub(crate) attributes: Vec<(Range<usize>, Option<Range<usize>>)>,
    /// Where its tag is over.
    pub(crate) ends: usize,
}

/// The bytes of a script.
pub(crate) struct Bytes<'t>(pub(crate) &'t [u8]);

impl Bytes<'_> {
    /// Each string, template, pattern and comment, the first one first.
    pub(crate) fn asides(&self) -> Vec<(Range<usize>, Aside)> {
        let mut asides = Vec::new();
        let mut at = 0;
        while at < self.0.len() {
            let (end, aside) = self.passed(at);
            if let Some(aside) = aside {
                asides.push((at..end, aside));
            }
            at = end;
        }
        asides
    }

    fn from(&self, at: usize) -> &[u8] {
        self.0.get(at..).unwrap_or_default()
    }

    /// Where the string, the template, the pattern or the comment ends that stands at `at`; the next byte for code.
    fn passed(&self, at: usize) -> (usize, Option<Aside>) {
        match self.from(at) {
            [b'/', b'/', ..] => (self.after(at + 2, b"\n"), Some(Aside::Other)),
            [b'/', b'*', ..] => (self.after(at + 2, b"*/"), Some(Aside::Other)),
            [quote @ (b'"' | b'\''), ..] => (self.quoted(at, *quote), Some(Aside::Words)),
            [b'`', ..] => (self.template(at), Some(Aside::Words)),
            [b'/', ..] if self.begins_pattern(at) => {
                (self.quoted(at, b'/'), Some(Aside::Other))
            }
            _ => (at + 1, None),
        }
    }

    /// Where the next `end` from `at` on is over.
    fn after(&self, at: usize, end: &[u8]) -> usize {
        let found = self
            .from(at)
            .windows(end.len())
            .position(|part| part == end);
        found.map_or(self.0.len(), |found| at + found + end.len())
    }

    /// Where the string or the pattern at `at` ends: at `quote`, or with its line. A `/` in the square brackets of a pattern
    /// ends none.
    fn quoted(&self, at: usize, quote: u8) -> usize {
        let mut at = at + 1;
        let mut within = false;
        while let Some(byte) = self.0.get(at) {
            match byte {
                b'\\' => at += 1,
                b'\n' => return at,
                b'[' if quote == b'/' => within = true,
                b']' => within = false,
                byte if *byte == quote && !within => return at + 1,
                _ => {}
            }
            at += 1;
        }
        self.0.len()
    }

    /// Where the template at `at` ends.
    fn template(&self, at: usize) -> usize {
        let mut at = at + 1;
        while let Some(byte) = self.0.get(at) {
            match byte {
                b'\\' => at += 2,
                b'`' => return at + 1,
                b'$' if self.0.get(at + 1) == Some(&b'{') => at = self.braced(at + 1),
                _ => at += 1,
            }
        }
        self.0.len()
    }

    /// Where the braces that open at `at` are closed.
    fn braced(&self, mut at: usize) -> usize {
        let mut deep = 0;
        while let Some(byte) = self.0.get(at) {
            deep += i32::from(*byte == b'{') - i32::from(*byte == b'}');
            at = self.passed(at).0;
            if deep == 0 {
                break;
            }
        }
        at
    }

    /// How long the name is that stands at `at`, with the signs that a tag or an attribute may hold.
    fn name(&self, at: usize) -> usize {
        let is_part =
            |byte: &&u8| byte.is_ascii_alphanumeric() || b"-_:.$".contains(byte);
        self.from(at).iter().take_while(is_part).count()
    }

    fn after_blanks(&self, at: usize) -> usize {
        at + self
            .from(at)
            .iter()
            .take_while(|byte| byte.is_ascii_whitespace())
            .count()
    }

    /// The element of the browser's own that opens at `at` in JSX; none for a component, a type or a comparison.
    pub(crate) fn element(&self, at: usize) -> Option<Element> {
        let [b'<', b'a'..=b'z', ..] = self.from(at) else {
            return None;
        };
        let mut at = at + 1 + self.name(at + 1);
        let mut attributes = Vec::new();
        loop {
            at = self.after_blanks(at);
            match self.from(at) {
                [b'>', ..] => {
                    return Some(Element {
                        attributes,
                        ends: at + 1,
                    })
                }
                [b'/', b'>', ..] => {
                    return Some(Element {
                        attributes,
                        ends: at + 2,
                    })
                }
                [b'/', b'/' | b'*', ..] => at = self.passed(at).0,
                [b'{', ..] => at = self.braced(at),
                _ => {
                    let name = at..at + self.name(at);
                    at = self.after_blanks(name.end);
                    let mut value = None;
                    if self.from(at).starts_with(b"=") {
                        at = self.after_blanks(at + 1);
                        let begins = at;
                        at = match self.from(at) {
                            [b'{', ..] => self.braced(at),
                            // A string of JSX holds the ends of lines and no sign that `\\` hides.
                            [quote @ (b'"' | b'\''), ..] => self.after(at + 1, &[*quote]),
                            _ => return None,
                        };
                        value = Some(begins..at);
                    }
                    (!name.is_empty()).then_some(())?;
                    attributes.push((name, value));
                }
            }
        }
    }

    /// Whether the `/` at `at` begins a pattern: it divides after a value.
    fn begins_pattern(&self, at: usize) -> bool {
        let before = self.0.get(..at).unwrap_or_default().trim_ascii_end();
        before
            .last()
            .is_none_or(|byte| b"(,=:[!&|?{};+>".contains(byte))
            || before.ends_with(b"return")
    }
}
