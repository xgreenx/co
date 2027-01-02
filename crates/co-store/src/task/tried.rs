//! What a summary says was tried and failed.

use std::sync::LazyLock;

use co_core::pattern;
use regex::Regex;

use super::Summary;

/// The opening of the part: a name in bold, at the start of a line or behind another part, or a heading, each with whatever
/// follows the name behind a comma or an `and`; or the plain name at the start of a line.
static OPENS: LazyLock<Regex> = pattern!(
    r"(?ix)
    (?: (?:^[\s\#-]*|\s) \*\* (?:tried|failed(?:\ once|\ on\ the\ way)?) (?:,[^*]*|\ (?:and|but|or)\b[^*]*)? \s*[:.]?\*\*\s*[:.]?
      | ^\s*\#+\s* (?:tried|failed(?:\ once|\ on\ the\ way)?) (?:,.*|\ (?:and|but|or)\b.*)? [:.]?$
      | ^\s*(?:[-*]\s+)? (?:tried(?:\ and\ (?:failed|dropped|refused|wrong))?|failed) \s*(?:[:.]|$)
    )\s*"
);
/// A line that opens another part: a heading, a name in bold, or a name and a colon without a bullet before it.
static NEXT: LazyLock<Regex> =
    pattern!(r"^\s*(?:#|\*\*[^*]+\*\*|[A-Z][A-Za-z ,]{2,40}:(?:\s|$))");
/// An entry of a list that begins with a name in bold: another part, or an entry of this one.
static NAMED: LazyLock<Regex> = pattern!(r"^\s*[-*]\s+\*\*[^*]+\*\*");
/// Another part that opens on the same line.
static BESIDE: LazyLock<Regex> = pattern!(r"\s\*\*[A-Z][^*]*[:.]\*\*");
/// The mark before an entry of a list, and how deep it stands.
static BULLET: LazyLock<Regex> = pattern!(r"^(\s*)(?:[-*]|\d+[.)])\s+");
/// An entry that says that there was none, whatever stands behind it.
static NONE: LazyLock<Regex> = pattern!(
    r"(?ix)^(?:nothing|none)
    (?:\ (?:so\ far|yet|else|here|new|noted|open|that\ i\ know\ of|(?:was\ )?(?:tried|failed)(?:\ that\ is\ noted)?))?
    \s*(?:[.;,:(].*)?$"
);

/// The line that opens the part, as far as it tells where the part ends.
struct Opening {
    /// How deep its own bullet stands; none where it is no entry of a list.
    depth: Option<usize>,
    /// Whether an entry stands on the line itself.
    has_entry: bool,
}

impl Opening {
    /// Whether `line` opens another part. An entry with a name in bold does where the parts are entries of one list, as this
    /// one is, or where this one stands whole on its line.
    fn ends_at(&self, line: &str) -> bool {
        let is_beside = || match self.depth {
            Some(depth) => Opening::depth(line).is_some_and(|its| its <= depth),
            None => self.has_entry,
        };
        NEXT.is_match(line) || (NAMED.is_match(line) && is_beside())
    }

    /// How deep the bullet of `line` stands; none where it has none.
    fn depth(line: &str) -> Option<usize> {
        BULLET.captures(line)?.get(1).map(|blanks| blanks.len())
    }
}

impl Summary {
    /// Each entry of its part on what was tried and failed, on one line; none where it has no such part, or says that there was
    /// nothing.
    pub fn tried(&self) -> Vec<String> {
        let mut lines = self.text.lines();
        let Some((line, first)) = lines.by_ref().find_map(|line| {
            let opens = OPENS.find(line)?;
            Some((line, &line[opens.end()..]))
        }) else {
            return Vec::new();
        };
        let (first, ends) = match BESIDE.find(&format!(" {first}")) {
            Some(next) => (&first[..next.start().saturating_sub(1)], true),
            None => (first, false),
        };
        let opening = Opening {
            depth: Opening::depth(line),
            has_entry: !first.trim().is_empty(),
        };
        let mut entries: Vec<String> = vec![first.trim().to_owned()];
        let rest = lines.take_while(|line| !ends && !opening.ends_at(line));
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
