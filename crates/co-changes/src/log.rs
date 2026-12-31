//! The changelog: its open part, and the versions below it.

use std::{
    iter,
    str::FromStr,
};

use crate::{
    checkout::{
        LOG,
        Refused,
    },
    notes::{
        Note,
        Section,
    },
    number,
};

/// What ends a line, `\r` aside, which no text that was read holds.
pub(crate) const LINE_ENDS: [char; 9] = [
    '\n', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
    '\u{2029}',
];

/// The heading of the open part.
const OPEN: &str = "## Not released yet";

/// The most bytes of a version's part that its release tells. GitHub takes a text of 125,000 characters, and the release
/// puts its download lines and the lines of the pin around the part.
const MOST: usize = 120_000;

/// The changelog, cut at its open part.
pub(crate) struct Log {
    /// What stands before the open part.
    before: String,
    /// The open part without its heading.
    pub(crate) open: String,
    /// The versions after it.
    versions: String,
}

impl FromStr for Log {
    type Err = Refused;

    fn from_str(text: &str) -> Result<Self, Refused> {
        let lines: Vec<_> = text.split_inclusive(LINE_ENDS).collect();
        let mut heads = (0..lines.len()).filter(|at| lines[*at].starts_with("## "));
        let first = heads.next().ok_or(Refused::NoVersions)?;
        let (open, after) = if lines[first].trim_end() == OPEN {
            (first + 1, heads.next().unwrap_or(lines.len()))
        } else {
            (first, first)
        };
        Ok(Self {
            before: lines[..first].concat(),
            open: lines[open..after].concat(),
            versions: lines[after..].concat(),
        })
    }
}

impl Log {
    /// The next version's part: what stands in the open one, and each note's items at the end of its section.
    pub(crate) fn part(&self, notes: &[Note]) -> Result<String, Refused> {
        let mut above = String::new();
        let mut written: Vec<(Section, String)> = Vec::new();
        for line in self.open.split_inclusive('\n') {
            let bare = line.trim_end_matches('\n');
            if let Some(section) =
                Section::ALL.into_iter().find(|one| one.title() == bare)
            {
                written.push((section, line[bare.len()..].to_owned()));
            } else {
                let last = written.last_mut().map_or(&mut above, |(_, text)| text);
                last.push_str(line);
            }
        }
        if above.split('\n').any(|line| line.starts_with("- ")) {
            return Err(Refused::Above);
        }
        let mut parts = Vec::new();
        for section in Section::ALL {
            let mut old = written.iter().filter(|(of, _)| *of == section);
            let first = old.next().map_or("", |(_, text)| text);
            if old.next().is_some() {
                return Err(Refused::Twice(section));
            }
            let items = notes.iter().filter(|note| note.section == section);
            let text = iter::once(first)
                .chain(items.map(|note| note.text.as_str()))
                .filter(|text| !text.is_empty())
                .map(|text| text.trim_matches('\n'))
                .collect::<Vec<_>>()
                .join("\n");
            if !text.is_empty() {
                parts.push(format!("{}\n\n{text}", section.title()));
            }
        }
        Ok(parts.join("\n\n") + "\n")
    }

    /// The newest version's part as its release tells it: whole, or its first items and then the link `whole` to all.
    pub(crate) fn told(&self, whole: &str) -> String {
        let lines = self.versions.split_inclusive(LINE_ENDS).skip(1);
        let part: String = lines.take_while(|line| !line.starts_with("## ")).collect();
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
        format!("{first}\n\n**There is more:** [{LOG}]({whole}) tells every change.\n")
    }

    /// The changelog with the open part under the number `version`.
    pub(crate) fn cut(&self, version: &str, notes: &[Note]) -> Result<String, Refused> {
        if number::places(version).is_none() {
            return Err(Refused::NoVersion(version.to_owned()));
        }
        let head = format!("## {version}");
        if self.versions.split(LINE_ENDS).any(|line| line == head) {
            return Err(Refused::Told(version.to_owned()));
        }
        let part = self.part(notes)?;
        if part.trim().is_empty() {
            return Err(Refused::Nothing);
        }
        Ok(format!(
            "{}{head}\n\n{part}\n{}",
            self.before, self.versions
        ))
    }
}
