//! A note: list items, and the section of the changelog that they go into.

use std::{
    fs,
    path::PathBuf,
};

use crate::{
    checkout::{
        Refused,
        unix,
    },
    log::LINE_ENDS,
};

/// A section of a version's part of the changelog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// What a company has to do.
    Do,
    /// What it may add.
    May,
    /// What is otherwise than before.
    Changed,
}

impl Section {
    /// Each section, as they follow each other in the changelog.
    pub const ALL: [Self; 3] = [Self::Do, Self::May, Self::Changed];

    /// Its word in the name of a note.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Do => "do",
            Self::May => "may",
            Self::Changed => "changed",
        }
    }

    /// Its line in the changelog.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Do => "**What you have to do**",
            Self::May => "**What you may add**",
            Self::Changed => "**Changed**",
        }
    }

    /// The section of the note named `file`; none for a name that no note has.
    pub(crate) fn of(file: &str) -> Option<Self> {
        let (what, section) = file.strip_suffix(".md")?.split_once('.')?;
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        if what.is_empty() || !what.chars().all(plain) {
            return None;
        }
        Self::ALL.into_iter().find(|one| one.name() == section)
    }
}

/// A note as its file holds it.
#[derive(Debug)]
pub(crate) struct Note {
    pub(crate) section: Section,
    pub(crate) path: PathBuf,
    pub(crate) text: String,
}

impl Note {
    /// The note at `path`, whose name and shape are a note's.
    pub(crate) fn read(path: PathBuf) -> Result<Self, Refused> {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let Some(section) = Section::of(&name) else {
            return Err(Refused::Name(name));
        };
        // Of a link it tells the link itself.
        if !fs::symlink_metadata(&path).is_ok_and(|found| found.is_file()) {
            return Err(Refused::NoFile(name));
        }
        let text = match fs::read_to_string(&path) {
            Ok(text) => unix(text),
            Err(source) => return Err(Refused::File { path, source }),
        };
        let item = |line: &str| line.starts_with("- ");
        let reads = |line: &str| line.is_empty() || item(line) || line.starts_with("  ");
        if !item(&text) || !text.split(LINE_ENDS).all(reads) {
            return Err(Refused::Shape(name));
        }
        Ok(Self {
            section,
            path,
            text,
        })
    }

    /// A version's part of the changelog: the items of `notes`, each at the end of its section.
    pub(crate) fn part(notes: &[Self]) -> String {
        let parts = Section::ALL.into_iter().filter_map(|section| {
            let own = notes.iter().filter(|note| note.section == section);
            let items: Vec<&str> = own.map(|note| note.text.trim_matches('\n')).collect();
            (!items.is_empty())
                .then(|| format!("{}\n\n{}", section.title(), items.join("\n")))
        });
        parts.collect::<Vec<_>>().join("\n\n") + "\n"
    }
}
