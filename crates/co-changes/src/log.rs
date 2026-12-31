//! The changelog: its versions, the newest first.

use std::str::FromStr;

use crate::{
    checkout::Refused,
    number,
};

/// What ends a line, `\r` aside, which no text that was read holds.
pub(crate) const LINE_ENDS: [char; 9] = [
    '\n', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
    '\u{2029}',
];

/// How the heading of a version begins.
const HEAD: &str = "## ";

/// The changelog, cut above its first version.
pub(crate) struct Log {
    /// What stands before the versions.
    before: String,
    versions: String,
}

impl FromStr for Log {
    type Err = Refused;

    fn from_str(text: &str) -> Result<Self, Refused> {
        let lines: Vec<_> = text.split_inclusive(LINE_ENDS).collect();
        let first = lines.iter().position(|line| line.starts_with(HEAD));
        let (before, versions) = lines.split_at(first.ok_or(Refused::NoVersions)?);
        let head = versions.first().map_or("", |line| line.trim_end());
        if head.strip_prefix(HEAD).and_then(number::places).is_none() {
            return Err(Refused::Unversioned(head.to_owned()));
        }
        Ok(Self {
            before: before.concat(),
            versions: versions.concat(),
        })
    }
}

impl Log {
    /// The changelog with `part` above its versions, under the number `version`.
    pub(crate) fn cut(&self, version: &str, part: &str) -> Result<String, Refused> {
        if number::places(version).is_none() {
            return Err(Refused::NoVersion(version.to_owned()));
        }
        let head = format!("{HEAD}{version}");
        if self.versions.split(LINE_ENDS).any(|line| line == head) {
            return Err(Refused::Told(version.to_owned()));
        }
        if part.trim().is_empty() {
            return Err(Refused::Nothing);
        }
        Ok(format!(
            "{}{head}\n\n{part}\n{}",
            self.before, self.versions
        ))
    }
}
