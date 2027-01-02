//! What a summary says was tried and failed.

use std::sync::LazyLock;

use co_core::pattern;
use regex::Regex;

use super::Summary;

/// The opening of the part: at the start of a line, or in bold behind another part.
static OPENS: LazyLock<Regex> = pattern!(
    r"(?i)(?:^[\s#*-]*|\s\*\*)tried(?: and failed)?\s*(?:[:.]\s*\**|\**\s*[:.]|\*\*|$)\s*"
);
/// A line that opens another part: a heading, a name in bold, or a name and a colon without a bullet before it.
static NEXT: LazyLock<Regex> =
    pattern!(r"^\s*(?:#|(?:[-*]\s+)?\*\*[^*]+\*\*|[A-Z][A-Za-z ,]{2,40}:(?:\s|$))");
/// Another part that opens on the same line.
static BESIDE: LazyLock<Regex> = pattern!(r"\s\*\*[A-Z][^*]*[:.]\*\*");
/// The mark before an entry of a list.
static BULLET: LazyLock<Regex> = pattern!(r"^\s*(?:[-*]|\d+[.)])\s+");
/// An entry that says that there was none.
static NONE: LazyLock<Regex> = pattern!(r"(?i)^(?:nothing|none)\b.{0,30}$");

impl Summary {
    /// Each entry of its part on what was tried and failed, on one line; none where it has no such part, or says that there was
    /// nothing.
    pub fn tried(&self) -> Vec<String> {
        let mut lines = self.text.lines();
        let Some(first) = lines.by_ref().find_map(|line| {
            let opens = OPENS.find(line)?;
            Some(&line[opens.end()..])
        }) else {
            return Vec::new();
        };
        let (first, ends) = match BESIDE.find(&format!(" {first}")) {
            Some(next) => (&first[..next.start().saturating_sub(1)], true),
            None => (first, false),
        };
        let mut entries: Vec<String> = vec![first.trim().to_owned()];
        let rest = lines.take_while(|line| !ends && !NEXT.is_match(line));
        for line in rest {
            match (BULLET.find(line), entries.last_mut()) {
                (None, Some(last)) => {
                    last.push(' ');
                    last.push_str(line.trim());
                }
                (mark, _) => {
                    let from = mark.map_or(0, |mark| mark.end());
                    entries.push(line[from..].trim().to_owned());
                }
            }
        }
        let entries = entries.iter().map(|entry| entry.trim());
        entries
            .filter(|entry| !entry.is_empty() && !NONE.is_match(entry))
            .map(str::to_owned)
            .collect()
    }
}
