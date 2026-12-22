//! A verdict's text as the review gate reads it: the blocks it quotes between fences, and the parts its numbered
//! findings and section headings cut it into.

use std::sync::LazyLock;

use regex::Regex;

use crate::text::word;

/// A numbered finding's first line.
static FINDING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+\.\s").expect("a valid pattern"));
/// A line opening or closing a Markdown fenced block, whose numbered lines are quoted text, not findings: a list
/// item's marker when the quote is the item's first line (`   - ```yaml`, `1. ```yaml`), its fence and what follows
/// it. Any indent, since a quote under a `   - ` sub-bullet sits deeper than CommonMark's three spaces.
static FENCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[ \t]*((?:[-*+]|\d{1,9}[.)])[ \t]+)?(`{3,}|~{3,})(.*)").expect("a valid pattern"));
/// The heading of a section after a verdict's findings, up to its name: the components its diff can affect
/// or the pass's findings, with a heading's marks before it.
static SECTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[#*_]+[ \t]*)?(?:Components|Pass findings)").expect("a valid pattern"));
/// What follows a section heading's name: words, then a colon ending the line (`## Components:`).
static SECTION_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[^\n]*:[\s*_]*\z").expect("a valid pattern"));

/// A verdict's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VerdictText<'a>(&'a str);

/// A verdict's lines outside its fenced blocks, with their offsets, and the first fence no fence of its own closes.
struct Fences<'a> {
    outside: Vec<(usize, &'a str)>,
    stray: Option<&'a str>,
}

impl<'a> VerdictText<'a> {
    /// The verdict `body`.
    pub fn new(body: &'a str) -> VerdictText<'a> {
        VerdictText(body)
    }

    /// The verdict cut at each numbered finding and section heading outside its fenced blocks: the text before the
    /// first, each finding and each section, which together hold every line, so a typed finding anywhere sits in one.
    pub fn parts(self) -> Vec<&'a str> {
        let body = self.0;
        let cuts: Vec<usize> = self
            .fences()
            .outside
            .into_iter()
            .filter(|(_, line)| FINDING.is_match(line) || is_section(line))
            .map(|(at, _)| at)
            .collect();
        let starts = std::iter::once(0).chain(cuts.iter().copied());
        let ends = cuts.iter().copied().chain(std::iter::once(body.len()));
        starts
            .zip(ends)
            .map(|(start, end)| &body[start..end])
            .filter(|part| !part.trim().is_empty())
            .collect()
    }

    /// The line of the first fence whose block no fence of its own closes: which lines that verdict quotes is a
    /// guess.
    pub fn unpaired(self) -> Option<&'a str> {
        self.fences().stray
    }

    /// As in CommonMark, a block ends at a fence of its opening fence's character, as long or longer, with nothing
    /// before or after it, so a quoted block may hold the other kind of fence or a list item opening with one; and a
    /// backtick fence's text holds no backtick, so a line opening with inline code opens no block. A list item's own
    /// line that opens a block (`   - ```yaml`) stays outside it, since it may be a finding's, and its block also
    /// ends with the item, at a line with text left of the fence (a tab reaches the next multiple of four columns).
    /// A block a line under an item opens keeps a quote's unindented lines, as verdicts write them. A block that ends
    /// with its item keeps its lines quoted, and one no fence closes is read as text.
    fn fences(self) -> Fences<'a> {
        let body = self.0;
        let mut outside = Vec::new();
        let mut held = Vec::new();
        let mut stray = None;
        let mut opened: Option<String> = None;
        let mut column: Option<usize> = None;
        let mut opener = "";
        let mut at = 0;
        for line in body.split_inclusive('\n') {
            let expanded = expand_tabs(line);
            let fence = FENCE.captures(&expanded);
            if let Some(open) = &opened {
                let closes = fence.as_ref().is_some_and(|f| {
                    f.get(1).is_none()
                        && f[2].chars().next() == open.chars().next()
                        && f[2].len() >= open.len()
                        && f[3].trim().is_empty()
                });
                if closes {
                    opened = None;
                    held.clear();
                    at += line.len();
                    continue;
                }
                let indent = expanded.len() - expanded.trim_start_matches(' ').len();
                if column.is_none_or(|column| expanded.trim().is_empty() || indent >= column) {
                    held.push((at, line));
                    at += line.len();
                    continue;
                }
                stray = stray.or(Some(opener));
                opened = None;
                held.clear();
            }
            match fence {
                Some(f) if !(f[2].starts_with('`') && f[3].contains('`')) => {
                    let item = f.get(1).is_some();
                    opened = Some(f[2].to_owned());
                    column = item.then(|| f.get(2).map_or(0, |fence| fence.start()));
                    opener = line;
                    held.clear();
                    if item {
                        outside.push((at, line));
                    } else {
                        held.push((at, line));
                    }
                }
                _ => outside.push((at, line)),
            }
            at += line.len();
        }
        let unclosed = opened.is_some().then_some(opener);
        outside.extend(held);
        Fences {
            outside,
            stray: stray.or(unclosed),
        }
    }
}

/// A section heading: its name standing alone, then words and a colon ending the line.
fn is_section(line: &str) -> bool {
    SECTION.find(line).is_some_and(|name| {
        let rest = &line[name.end()..];
        !rest
            .chars()
            .next()
            .is_some_and(|c| word(c) || matches!(c, '/' | '.' | '-'))
            && SECTION_END.is_match(rest)
    })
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
