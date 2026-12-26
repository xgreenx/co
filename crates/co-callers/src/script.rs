//! JavaScript and TypeScript as text: which lines define a name or bring one in, and where strings and comments stand.

use co_core::pattern;
use co_core::regex::Regex;
use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::LazyLock;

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
    matches!(ending, "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts")
}

/// The name that `line` defines, and whether that is a type.
pub(crate) fn defines(line: &str) -> Option<(&str, bool)> {
    let found = ITEM.captures(line)?;
    Some((found.get(2)?.as_str(), found.get(1).is_some()))
}

/// The last of `lines` that belongs to the definition on the line `at`, both from 0: what follows it at the margin, but for
/// a bracket that closes, begins another.
pub(crate) fn last(lines: &[&str], at: usize) -> usize {
    let more = lines
        .iter()
        .skip(at + 1)
        .take_while(|line| line.trim().is_empty() || line.starts_with([' ', '\t', '}', ')', ']']));
    let blank = more.clone().collect::<Vec<_>>();
    let blank = blank.iter().rev().take_while(|line| line.trim().is_empty()).count();
    at + more.count() - blank
}

/// The lines of `text`, from 1, that bring names in: nothing runs there.
pub(crate) fn imports(text: &str) -> BTreeSet<u32> {
    let line = |at: usize| text.get(..at).map_or(0, |before| before.matches('\n').count()) + 1;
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

/// Each string, template, pattern and comment of `text`, the first one first.
pub(crate) fn asides(text: &str) -> Vec<(Range<usize>, Aside)> {
    let bytes = text.as_bytes();
    let mut asides = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let (length, aside) = passed(bytes, at);
        if let Some(aside) = aside {
            asides.push((at..at + length, aside));
        }
        at += length;
    }
    asides
}

/// How many bytes the string, the template, the pattern or the comment has that stands at `at`; one of code else.
fn passed(text: &[u8], at: usize) -> (usize, Option<Aside>) {
    let rest = text.get(at..).unwrap_or_default();
    let to = |end: &[u8]| {
        let after = rest.get(2..).unwrap_or_default();
        let found = after.windows(end.len()).position(|part| part == end);
        found.map_or(rest.len(), |found| 2 + found + end.len())
    };
    match rest {
        [b'/', b'/', ..] => (to(b"\n"), Some(Aside::Other)),
        [b'/', b'*', ..] => (to(b"*/"), Some(Aside::Other)),
        [quote @ (b'"' | b'\''), ..] => (quoted(rest, *quote), Some(Aside::Words)),
        [b'`', ..] => (template(text, at) - at, Some(Aside::Words)),
        [b'/', ..] if begins_pattern(text.get(..at).unwrap_or_default()) => (quoted(rest, b'/'), Some(Aside::Other)),
        _ => (1, None),
    }
}

/// How long the string or the pattern is that `rest` begins with, which ends at `quote` or with its line. A `/` in the
/// square brackets of a pattern ends none.
fn quoted(rest: &[u8], quote: u8) -> usize {
    let mut at = 1;
    let mut within = false;
    while let Some(byte) = rest.get(at) {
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
    rest.len()
}

/// Where the template that begins at `at` ends.
fn template(text: &[u8], mut at: usize) -> usize {
    at += 1;
    while let Some(byte) = text.get(at) {
        match byte {
            b'\\' => at += 2,
            b'`' => return at + 1,
            b'$' if text.get(at + 1) == Some(&b'{') => {
                let mut deep = 0;
                at += 1;
                while let Some(byte) = text.get(at) {
                    deep += i32::from(*byte == b'{') - i32::from(*byte == b'}');
                    at += passed(text, at).0;
                    if deep == 0 {
                        break;
                    }
                }
            }
            _ => at += 1,
        }
    }
    text.len()
}

/// Whether a `/` after `before` begins a pattern: it divides after a value.
fn begins_pattern(before: &[u8]) -> bool {
    let before = before.trim_ascii_end();
    before.last().is_none_or(|byte| b"(,=:[!&|?{};+>".contains(byte)) || before.ends_with(b"return")
}
