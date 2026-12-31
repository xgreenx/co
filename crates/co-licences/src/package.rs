//! A crate of others: its licence texts, and the notices in its sources.

use std::{
    fmt,
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use indexmap::IndexSet;

use crate::checkout::Missing;

/// Words of the grants themselves: a notice, a list or a licence's bare name holds none of them.
const GRANTS: [&str; 9] = [
    "permission is hereby granted",
    "permission to use, copy, modify, and/or distribute this software",
    "terms and conditions for use, reproduction",
    "this is free and unencumbered software",
    "boost software license",
    "redistribution and use in source and binary forms",
    "unicode license",
    "cc0 1.0 universal",
    "freely, subject to the following restrictions",
];
/// What the name of a licence file holds.
const NAMES: [&str; 5] = ["license", "licence", "copying", "copyright", "notice"];
/// The ends of the names of sources.
const SOURCES: [&str; 10] = ["c", "cc", "cpp", "h", "hpp", "m", "metal", "rs", "s", "S"];
/// The folders of a package that no program is built from.
const NOT_BUILT: [&str; 3] = ["benches", "examples", "tests"];

/// A crate of others inside the program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Package {
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) license: String,
    pub(crate) repository: String,
    pub(crate) authors: Vec<String>,
    pub(crate) folder: PathBuf,
}

impl fmt::Display for Package {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.name, self.version)
    }
}

impl Package {
    /// The licence files of the package, those beside others' code in it included.
    pub(crate) fn texts(&self) -> Result<Vec<String>, Missing> {
        let mut texts = Vec::new();
        for file in self.files()? {
            let name = file
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            if NAMES.iter().any(|part| name.contains(part)) && !is_source(&file) {
                let text = read(&file)?.trim().to_owned();
                if !text.is_empty() {
                    texts.push(text);
                }
            }
        }
        Ok(texts)
    }

    /// The comments in the sources that hold a copyright line, each once.
    pub(crate) fn notices(&self) -> Result<IndexSet<String>, Missing> {
        let mut notices = IndexSet::new();
        for file in self.files()? {
            let below = file.strip_prefix(&self.folder).unwrap_or(&file);
            let built = !below
                .iter()
                .any(|part| NOT_BUILT.iter().any(|not| part == *not));
            if built && is_source(&file) {
                notices.extend(comments(&read(&file)?));
            }
        }
        Ok(notices)
    }

    /// The standard MIT text `text`, with those who hold the copyright.
    pub(crate) fn mit(&self, text: &str) -> String {
        let holders = match self.authors.as_slice() {
            [] => format!("the authors of {}, {}", self.name, self.repository),
            authors => authors.join(", "),
        };
        format!("MIT License\n\nCopyright (c) {holders}\n\n{text}")
    }

    /// The files of the package, in the order of their paths.
    fn files(&self) -> Result<Vec<PathBuf>, Missing> {
        let mut files = Vec::new();
        let mut folders = vec![self.folder.clone()];
        while let Some(folder) = folders.pop() {
            let entries =
                fs::read_dir(&folder).and_then(Iterator::collect::<Result<Vec<_>, _>>);
            for entry in entries.map_err(Missing::at(&folder))? {
                let path = entry.path();
                // Of a link to a folder it tells the link, so none leads out of the package or around in it.
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    folders.push(path);
                } else if path.is_file() {
                    files.push(path);
                }
            }
        }
        files.sort();
        Ok(files)
    }
}

/// Whether one of `texts` grants a licence.
pub(crate) fn grants(texts: &[String]) -> bool {
    texts.iter().any(|text| {
        let words: Vec<_> = text.split_whitespace().collect();
        let text = words.join(" ").to_lowercase();
        GRANTS.iter().any(|grant| text.contains(grant))
    })
}

/// The text of `file`, whose bytes that are no UTF-8 show as such.
fn read(file: &Path) -> Result<String, Missing> {
    let bytes = fs::read(file).map_err(Missing::at(file))?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

fn is_source(file: &Path) -> bool {
    file.extension()
        .is_some_and(|end| SOURCES.iter().any(|source| end == *source))
}

/// The blocks of whole comment lines in `source` that hold a copyright line, and such a line that stands elsewhere.
fn comments(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut block: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in source.lines() {
        let begins = line.trim_start();
        inside = inside || begins.starts_with("/*");
        if inside || begins.starts_with("//") {
            block.push(line.trim_end());
        } else {
            found.push(block.join("\n"));
            block.clear();
            found.push(line.trim().to_owned());
        }
        inside = inside && !line.contains("*/");
    }
    found.push(block.join("\n"));
    found.retain(|text| has_copyright(text));
    found
}

/// Whether a copyright line stands in `text`: the word before the sign or a year, or the sign before a year.
fn has_copyright(text: &str) -> bool {
    let text = text.to_lowercase();
    let year = |rest: &str| {
        let mut signs = rest.chars();
        (0..4).all(|_| signs.next().is_some_and(char::is_numeric))
    };
    behind(&text, "copyright")
        .any(|rest| rest.starts_with("(c)") || rest.starts_with('©') || year(rest))
        || behind(&text, "(c)").any(year)
}

/// What follows each `word` in `text`, without the space between.
fn behind<'t>(text: &'t str, word: &'static str) -> impl Iterator<Item = &'t str> {
    let found = text.match_indices(word);
    found.map(move |(at, _)| text[at + word.len()..].trim_start())
}
