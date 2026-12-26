//! The changed lines of a file, and the patterns that settings tell them by.

use std::{
    collections::HashMap,
    ops::Range,
};

use regex::{
    Regex,
    RegexSet,
};
use serde::Deserialize;

/// A regular expression.
#[derive(Debug, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct Regexp(pub(crate) Regex);

impl TryFrom<String> for Regexp {
    type Error = regex::Error;

    fn try_from(text: String) -> Result<Regexp, regex::Error> {
        Regex::new(&text).map(Regexp)
    }
}

/// Regular expressions of which one match is enough; none matches nothing.
#[derive(Debug, Default, Deserialize)]
#[serde(try_from = "Vec<String>")]
pub(crate) struct AnyOf(pub(crate) RegexSet);

impl TryFrom<Vec<String>> for AnyOf {
    type Error = regex::Error;

    fn try_from(texts: Vec<String>) -> Result<AnyOf, regex::Error> {
        RegexSet::new(texts).map(AnyOf)
    }
}

impl AnyOf {
    /// The items of a file's `lines` that one of these marks, each as its lines from 0: from the mark to the line that
    /// closes it, no deeper than the mark. A mark that is a table's header holds all up to the next header.
    pub(crate) fn items(&self, lines: &[&str]) -> Vec<Range<usize>> {
        let mut items: Vec<Range<usize>> = Vec::new();
        for (at, mark) in lines
            .iter()
            .enumerate()
            .filter(|(_, line)| self.0.is_match(line))
        {
            if items.last().is_some_and(|item| item.contains(&at)) {
                continue;
            }
            let rest = lines.iter().skip(at + 1);
            let length = if mark.starts_with('[') {
                rest.take_while(|line| !line.starts_with('[')).count()
            } else {
                let closes = |line: &&str| {
                    indent(line) == indent(mark)
                        && line.trim_end().ends_with(['}', ';', ','])
                };
                rest.clone()
                    .position(closes)
                    .map_or(rest.count(), |last| last + 1)
            };
            items.push(at..at + 1 + length);
        }
        items
    }
}

/// How many characters of white space `line` opens with.
pub(crate) fn indent(line: &str) -> usize {
    line.chars().take_while(|c| c.is_whitespace()).count()
}

/// A line that a change adds or removes.
#[derive(Clone, Copy)]
pub(crate) struct Line<'p> {
    /// Its file's place among the change's files.
    pub(crate) file: usize,
    /// Whether the change adds it.
    pub(crate) added: bool,
    /// Its number from 1, at the head for an added line and at the base for a removed one.
    pub(crate) at: usize,
    /// The number at the head of the first line that the change leaves or adds there: its own for an added line, that
    /// of the line after it for a removed one.
    pub(crate) head: usize,
    /// Its text.
    pub(crate) text: &'p str,
}

impl<'p> Line<'p> {
    /// The lines that a change adds or removes, by its files' patches as GitHub gives them.
    pub(crate) fn all(patches: impl IntoIterator<Item = &'p str>) -> Vec<Line<'p>> {
        let mut lines = Vec::new();
        for (file, patch) in patches.into_iter().enumerate() {
            let (mut base, mut head) = (0, 0);
            for line in patch.lines() {
                if let Some(hunk) = line.strip_prefix("@@ ") {
                    (base, head) = Line::starts(hunk).unwrap_or((base, head));
                } else if let Some(text) = line.strip_prefix('-') {
                    lines.push(Line {
                        file,
                        added: false,
                        at: base,
                        head,
                        text,
                    });
                    base += 1;
                } else if let Some(text) = line.strip_prefix('+') {
                    lines.push(Line {
                        file,
                        added: true,
                        at: head,
                        head,
                        text,
                    });
                    head += 1;
                } else if !line.starts_with('\\') {
                    base += 1;
                    head += 1;
                }
            }
        }
        lines
    }

    /// The text at the base of the file whose text at the head is `head`, by its changed `lines` in their order.
    pub(crate) fn base(
        head: &[&'p str],
        lines: impl IntoIterator<Item = &'p Line<'p>>,
    ) -> Vec<&'p str> {
        let mut base = Vec::with_capacity(head.len());
        let mut next = 0;
        for line in lines {
            let until = line.head.saturating_sub(1);
            base.extend(head.get(next..until).unwrap_or_default());
            next = next.max(until);
            if line.added {
                next += 1;
            } else {
                base.push(line.text);
            }
        }
        base.extend(head.get(next..).unwrap_or_default());
        base
    }

    /// `lines` without those that only move among them, or get another indent.
    pub(crate) fn unmoved(mut lines: Vec<Line<'p>>) -> Vec<Line<'p>> {
        let mut moved: HashMap<&str, (usize, usize)> = HashMap::new();
        for line in &lines {
            let (added, removed) = moved.entry(line.text.trim()).or_default();
            *if line.added { added } else { removed } += 1;
        }
        for (added, removed) in moved.values_mut() {
            let both = (*added).min(*removed);
            (*added, *removed) = (both, both);
        }
        lines.retain(|line| {
            let Some((added, removed)) = moved.get_mut(line.text.trim()) else {
                return true;
            };
            let left = if line.added { added } else { removed };
            let stays = *left == 0;
            *left = left.saturating_sub(1);
            stays
        });
        lines
    }

    /// Where a hunk starts at the base and at the head, by its header without the leading `@@`: `-1,4 +1,6 @@`.
    fn starts(hunk: &str) -> Option<(usize, usize)> {
        let (base, head) = hunk.strip_prefix('-')?.split_once(" +")?;
        let start = |side: &str| side.split([',', ' ']).next()?.parse().ok();
        Some((start(base)?, start(head)?))
    }
}
