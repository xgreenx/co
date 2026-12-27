//! What a change does to the lines of each file, as `git diff -U0` writes it.

use std::{
    collections::BTreeMap,
    ops::Range,
    sync::LazyLock,
};

use co_core::{
    pattern,
    regex::Regex,
};

static HUNK: LazyLock<Regex> = pattern!(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@");

/// The files of a change, by their path at its head.
#[derive(Debug, Default)]
pub(crate) struct Change<'d> {
    /// What it does to each.
    pub(crate) files: BTreeMap<&'d str, Hunks<'d>>,
}

/// What a change does to one file, from its first line down.
#[derive(Debug, Default)]
pub(crate) struct Hunks<'d> {
    /// Its parts.
    pub(crate) parts: Vec<Hunk<'d>>,
    /// Whether the change takes the file away.
    pub(crate) gone: bool,
}

/// Lines that a change puts in the place of others.
#[derive(Debug, Default)]
pub(crate) struct Hunk<'d> {
    /// The lines it takes out, from 1. Where it takes out none, both ends name the line that the new ones stand before.
    pub(crate) old: Range<u32>,
    /// The lines it puts in, told the same way.
    pub(crate) new: Range<u32>,
    /// The text it takes out.
    pub(crate) removed: Vec<&'d str>,
    /// The text it puts in.
    pub(crate) added: Vec<&'d str>,
}

impl<'d> Change<'d> {
    /// The change that `diff` writes, without the files that it takes away.
    pub(crate) fn read(diff: &'d str) -> Change<'d> {
        let mut files: BTreeMap<&str, Hunks<'_>> = BTreeMap::new();
        let mut file = None;
        let mut before = None;
        let (mut removed, mut added) = (0, 0);
        for line in diff.lines() {
            let hunk = file
                .and_then(|file| files.get_mut(file))
                .and_then(|hunks| hunks.parts.last_mut());
            if removed > 0
                && let Some(text) = line.strip_prefix('-')
            {
                removed -= 1;
                hunk.into_iter().for_each(|hunk| hunk.removed.push(text));
            } else if added > 0
                && let Some(text) = line.strip_prefix('+')
            {
                added -= 1;
                hunk.into_iter().for_each(|hunk| hunk.added.push(text));
            } else if let Some(name) = line.strip_prefix("--- ") {
                before = name.strip_prefix("a/");
            } else if let Some(name) = line.strip_prefix("+++ ") {
                let after = name.strip_prefix("b/");
                file = after.or(before);
                if let Some(file) = file {
                    files.entry(file).or_default().gone = after.is_none();
                }
            } else if let Some(hunk) = Hunk::headed(line) {
                (removed, added) =
                    (hunk.old.end - hunk.old.start, hunk.new.end - hunk.new.start);
                if let Some(hunks) = file.and_then(|file| files.get_mut(file)) {
                    hunks.parts.push(hunk);
                }
            }
        }
        files.retain(|_, hunks| !hunks.gone);
        Change { files }
    }
}

/// Whether `line` is a comment, whose further lines begin with a star in a script, or brings a name into a script.
pub(crate) fn runs_nothing(line: &str, is_script: bool) -> bool {
    let line = line.trim_start();
    line.starts_with("//")
        || is_script
            && ["*", "/*", "import "]
                .iter()
                .any(|begin| line.starts_with(begin))
}

impl Hunk<'_> {
    /// The hunk that `line` heads, without its text.
    fn headed(line: &str) -> Option<Self> {
        let found = HUNK.captures(line)?;
        let number = |group: usize| match found.get(group) {
            Some(number) => number.as_str().parse::<u32>().ok(),
            None => Some(1),
        };
        // git names the line before where there are none.
        let range = |start: u32, count: u32| {
            let start = if count == 0 { start + 1 } else { start };
            start..start + count
        };
        Some(Hunk {
            old: range(number(1)?, number(2)?),
            new: range(number(3)?, number(4)?),
            ..Hunk::default()
        })
    }

    /// Whether it changes more than comments and empty lines.
    pub(crate) fn changes_code(&self, is_script: bool) -> bool {
        let mut lines = self.removed.iter().chain(&self.added);
        lines.any(|line| !line.trim().is_empty() && !runs_nothing(line, is_script))
    }

    /// Whether it only takes out attributes, over several lines each too, with the comments beside them.
    pub(crate) fn bares(&self) -> bool {
        let lines = self.removed.iter().map(|line| line.trim());
        let lines: Vec<&str> = lines
            .filter(|line| !line.is_empty() && !line.starts_with("//"))
            .collect();
        self.new.is_empty()
            && lines.first().is_some_and(|line| line.starts_with("#["))
            && lines.last().is_some_and(|line| line.ends_with(']'))
    }
}
