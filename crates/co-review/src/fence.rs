//! A verdict's text as the review gate reads it: the blocks it quotes between fences.

use std::sync::LazyLock;

use co_core::pattern;
use regex::Regex;

/// A line opening or closing a Markdown fenced block, whose numbered lines are quoted text, not findings: a list
/// item's marker when the quote is the item's first line (`   - ```yaml`, `1. ```yaml`), its fence and what follows
/// it. Any indent, since a quote under a `   - ` sub-bullet sits deeper than CommonMark's three spaces.
pub(crate) static FENCE: LazyLock<Regex> =
    pattern!(r"^[ \t]*((?:[-*+]|\d{1,9}[.)])[ \t]+)?(`{3,}|~{3,})(.*)");

/// A verdict's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VerdictText<'a>(&'a str);

/// A fenced block a verdict's text opened and has not closed.
struct Opened<'a> {
    /// The line that opens it.
    line: &'a str,
    /// Its fence.
    fence: String,
    /// The fence's column where a list item's own line opens it: the block ends with the item.
    column: Option<usize>,
}

impl<'a> VerdictText<'a> {
    /// The verdict `body`.
    pub fn new(body: &'a str) -> VerdictText<'a> {
        VerdictText(body)
    }

    /// The line of the first fence whose block no fence of its own closes: which lines that verdict quotes is a
    /// guess.
    ///
    /// As in CommonMark, a block ends at a fence of its opening fence's character, as long or longer, with nothing
    /// before or after it, so a quoted block may hold the other kind of fence or a list item opening with one; and a
    /// backtick fence's text holds no backtick, so a line opening with inline code opens no block. The block of a list
    /// item's own line (`   - ```yaml`) also ends with the item, at a line with text left of the fence (a tab reaches
    /// the next multiple of four columns). A block a line under an item opens keeps a quote's unindented lines, as
    /// verdicts write them.
    pub fn unpaired(self) -> Option<&'a str> {
        let mut stray = None;
        let mut opened: Option<Opened<'a>> = None;
        for line in self.0.split_inclusive('\n') {
            let expanded = expand_tabs(line);
            let fence = FENCE.captures(&expanded);
            if let Some(open) = &opened {
                let closes = fence.as_ref().is_some_and(|f| {
                    f.get(1).is_none()
                        && f[2].chars().next() == open.fence.chars().next()
                        && f[2].len() >= open.fence.len()
                        && f[3].trim().is_empty()
                });
                if closes {
                    opened = None;
                    continue;
                }
                let indent = expanded.len() - expanded.trim_start_matches(' ').len();
                if open
                    .column
                    .is_none_or(|column| expanded.trim().is_empty() || indent >= column)
                {
                    continue;
                }
                stray = stray.or(Some(open.line));
                opened = None;
            }
            if let Some(f) = fence
                && !(f[2].starts_with('`') && f[3].contains('`'))
            {
                opened = Some(Opened {
                    line,
                    fence: f[2].to_owned(),
                    column: f.get(1).and(f.get(2)).map(|fence| fence.start()),
                });
            }
        }
        stray.or(opened.map(|open| open.line))
    }
}

/// `line` with each tab as the spaces to the next multiple of four columns, counted from the line's start.
fn expand_tabs(line: &str) -> String {
    let mut expanded = String::with_capacity(line.len());
    let mut column = 0;
    for c in line.chars() {
        match c {
            '\t' => {
                let pad = 4 - column % 4;
                expanded.extend(std::iter::repeat_n(' ', pad));
                column += pad;
            }
            '\n' | '\r' => {
                expanded.push(c);
                column = 0;
            }
            _ => {
                expanded.push(c);
                column += 1;
            }
        }
    }
    expanded
}
