//! What a change does to the lines of each file, as `git diff -U0` writes it.

use std::{
    borrow::Cow,
    collections::BTreeMap,
    ops::Range,
    sync::LazyLock,
};

use co_core::{
    Sha,
    pattern,
    regex::Regex,
};

use crate::Asked;

static HUNK: LazyLock<Regex> = pattern!(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@");

/// The files of a change, by their path at its head.
#[derive(Debug, Default)]
pub struct Change<'d> {
    /// What it does to each.
    pub files: BTreeMap<Cow<'d, str>, Hunks<'d>>,
}

/// What a change does to one file, from its first line down.
#[derive(Debug, Default)]
pub struct Hunks<'d> {
    /// Its parts.
    pub parts: Vec<Hunk<'d>>,
    /// Whether the change takes the file away.
    pub gone: bool,
    /// Whether it was not there before.
    pub is_new: bool,
}

/// Lines that a change puts in the place of others.
#[derive(Debug, Default)]
pub struct Hunk<'d> {
    /// The lines it takes out, from 1. Where it takes out none, both ends name the line that the new ones stand before.
    pub old: Range<u32>,
    /// The lines it puts in, told the same way.
    pub new: Range<u32>,
    /// The text it takes out.
    pub removed: Vec<&'d str>,
    /// The text it puts in.
    pub added: Vec<&'d str>,
}

impl<'d> Change<'d> {
    /// The words that ask git for what lies between two commits; paths may stand behind them. A file with another name is one
    /// that went and one that came.
    pub fn asked<'w>(from: &'w Sha, to: &'w Sha) -> Vec<&'w str> {
        Asked::words_to(from, Some(to))
    }

    /// The change that `diff` writes, without the files that it takes away.
    pub(crate) fn read(diff: &'d str) -> Change<'d> {
        let mut change = Change::read_all(diff);
        change.files.retain(|_, hunks| !hunks.gone);
        change
    }

    /// The same with those files.
    pub fn read_all(diff: &'d str) -> Change<'d> {
        let mut files: BTreeMap<Cow<'_, str>, Hunks<'_>> = BTreeMap::new();
        let mut file = None;
        let mut before = None;
        let (mut removed, mut added) = (0, 0);
        for line in diff.lines() {
            let hunk = file
                .as_ref()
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
                before = name.path_on("a/");
            } else if let Some(name) = line.strip_prefix("+++ ") {
                let after = name.path_on("b/");
                let (gone, is_new) = (after.is_none(), before.is_none());
                file = after.or(before.take());
                if let Some(file) = &file {
                    let hunks = files.entry(file.clone()).or_default();
                    (hunks.gone, hunks.is_new) = (gone, is_new);
                }
            } else if let Some(hunk) = Hunk::headed(line) {
                (removed, added) =
                    (hunk.old.end - hunk.old.start, hunk.new.end - hunk.new.start);
                if let Some(hunks) = file.as_ref().and_then(|file| files.get_mut(file)) {
                    hunks.parts.push(hunk);
                }
            }
        }
        Change { files }
    }

    /// Whether it adds the `line` of `file`.
    pub(crate) fn adds(&self, file: &str, line: u32) -> bool {
        let hunks = self.files.get(file).into_iter();
        let mut parts = hunks.flat_map(|hunks| &hunks.parts);
        parts.any(|part| part.new.contains(&line))
    }
}

/// A name in the head of a file's diff.
trait Headed {
    /// The path that it gives on the `side`, `a/` or `b/`; none for no file.
    fn path_on(&self, side: &str) -> Option<Cow<'_, str>>;

    /// What stands in the quotes that git puts around a name with a quote, a backslash or a sign that nobody sees.
    fn within_quotes(&self) -> Option<String>;
}

impl Headed for str {
    fn path_on(&self, side: &str) -> Option<Cow<'_, str>> {
        // A tab stands behind a name with a blank, in quotes or not.
        let name = self.strip_suffix('\t').unwrap_or(self);
        if let Some(name) = name.within_quotes() {
            return Some(Cow::Owned(name.strip_prefix(side)?.to_owned()));
        }
        name.strip_prefix(side).map(Cow::Borrowed)
    }

    fn within_quotes(&self) -> Option<String> {
        let quoted = self.strip_prefix('"')?.strip_suffix('"')?;
        let mut name = Vec::new();
        let mut bytes = quoted.bytes();
        while let Some(byte) = bytes.next() {
            if byte != b'\\' {
                name.push(byte);
                continue;
            }
            name.push(match bytes.next()? {
                b'a' => 7,
                b'b' => 8,
                b't' => b'\t',
                b'n' => b'\n',
                b'v' => 11,
                b'f' => 12,
                b'r' => b'\r',
                // Another sign is told by its number, in three digits of eight.
                first @ b'0'..=b'3' => {
                    let digits = [first, bytes.next()?, bytes.next()?];
                    u8::from_str_radix(str::from_utf8(&digits).ok()?, 8).ok()?
                }
                own => own,
            });
        }
        String::from_utf8(name).ok()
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
