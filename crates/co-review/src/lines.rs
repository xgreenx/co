//! The changed lines of a file, and the patterns that settings tell them by.

use std::collections::HashMap;
use std::ops::Range;

use regex::{Regex, RegexSet};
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
        for (at, mark) in lines.iter().enumerate().filter(|(_, line)| self.0.is_match(line)) {
            if items.last().is_some_and(|item| item.contains(&at)) {
                continue;
            }
            let rest = lines.iter().skip(at + 1);
            let length = if mark.starts_with('[') {
                rest.take_while(|line| !line.starts_with('[')).count()
            } else {
                let closes = |line: &&str| indent(line) == indent(mark) && line.trim_end().ends_with(['}', ';', ',']);
                rest.clone().position(closes).map_or(rest.count(), |last| last + 1)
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
    /// Its number at the head, from 1; for a removed line, that of the line after it.
    pub(crate) at: usize,
    /// Its text.
    pub(crate) text: &'p str,
}

impl<'p> Line<'p> {
    /// The lines that a change adds or removes, by its files' patches as GitHub gives them.
    pub(crate) fn all(patches: impl IntoIterator<Item = &'p str>) -> Vec<Line<'p>> {
        let mut lines = Vec::new();
        for (file, patch) in patches.into_iter().enumerate() {
            let mut at = 0;
            for line in patch.lines() {
                if let Some(hunk) = line.strip_prefix("@@ ") {
                    at = Line::head_start(hunk).unwrap_or(at);
                } else if let Some(text) = line.strip_prefix('-') {
                    lines.push(Line {
                        file,
                        added: false,
                        at,
                        text,
                    });
                } else if let Some(text) = line.strip_prefix('+') {
                    lines.push(Line {
                        file,
                        added: true,
                        at,
                        text,
                    });
                    at += 1;
                } else if !line.starts_with('\\') {
                    at += 1;
                }
            }
        }
        lines
    }

    /// The same, without a line that the change only indents, or moves, from one file to another too.
    pub(crate) fn of(patches: impl IntoIterator<Item = &'p str>) -> Vec<Line<'p>> {
        let mut lines = Line::all(patches);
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

    /// Where a hunk starts at the head, by its header without the leading `@@`: `-1,4 +1,6 @@`.
    fn head_start(hunk: &str) -> Option<usize> {
        let (_, head) = hunk.split_once('+')?;
        head.split([',', ' ']).next()?.parse().ok()
    }
}
