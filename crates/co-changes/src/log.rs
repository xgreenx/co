//! The changelog: its versions, the newest first.

use std::str::FromStr;

use crate::{
    checkout::{
        LOG,
        Refused,
    },
    notes::Section,
    number,
};

/// What ends a line, `\r` aside, which no text that was read holds.
pub(crate) const LINE_ENDS: [char; 9] = [
    '\n', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
    '\u{2029}',
];

/// How the heading of a version begins.
const HEAD: &str = "## ";

/// The most bytes of a version's part that its release tells. GitHub takes a text of 125,000 characters, and the release
/// puts its download lines and the lines of the pin around the part.
const MOST: usize = 120_000;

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
    /// The newest version's part as its release tells it: whole, or its first items and then the link `whole` to all.
    pub(crate) fn told(&self, whole: &str) -> String {
        let lines = self.versions.split_inclusive(LINE_ENDS).skip(1);
        let part: String = lines.take_while(|line| !line.starts_with(HEAD)).collect();
        if part.len() <= MOST {
            return part;
        }
        let mut at = 0;
        let mut end = 0;
        for line in part.split_inclusive('\n') {
            if line.starts_with("- ") {
                end = at;
            }
            at += line.len();
            if at > MOST {
                break;
            }
        }
        let first = part[..end].trim_end();
        // The heading of a section none of whose items fits.
        let first = Section::ALL
            .into_iter()
            .find_map(|section| first.strip_suffix(section.title()))
            .map_or(first, str::trim_end);
        format!("{first}\n\n**There is more:** [{LOG}]({whole}) tells every change.\n")
    }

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
