//! Text outside the records: a product repository's docs, the company's decisions, the owner's rules; sentence by
//! sentence, for a record or a playbook item that only restates one.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use co_core::company::OWNER;
use co_core::{Home, PyLines, json_lines};
use globset::{GlobBuilder, GlobMatcher};
use indexmap::IndexMap;
use regex::Regex;
use serde::Deserialize;
use thiserror::Error;

use super::KnowledgeError;
use super::checkout::Checkout;
use super::scope::Scope;
use super::words::{OVERLAP_MIN_WORDS, Words};

/// What a line of markdown starts with that is no part of its sentence, and the cell bars inside it.
static MARKUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\s>*#|-]+|\|").expect("a valid pattern"));
static SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").expect("a valid pattern"));
static DECISION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^- \*\*(D-\d{3})\b").expect("a valid pattern"));
/// The docs of a product repository a record may not restate.
const DOCS: [&str; 3] = ["README.md", "CLAUDE.md", "AGENTS.md"];

/// Why the text outside the records cannot be read.
#[derive(Debug, Error)]
pub enum OutsideError {
    /// A glob starting `~` with no home folder to read it as.
    #[error("{glob}: no home folder: {source}")]
    NoHome {
        /// The glob.
        glob: String,
        /// Why the home folder is unknown.
        source: io::Error,
    },
    /// A glob that is none.
    #[error("{glob}: {source}")]
    Pattern {
        /// The glob.
        glob: String,
        /// Why it is none.
        source: globset::Error,
    },
    /// A folder a glob walks that does not list.
    #[error("{}: {source}", .folder.display())]
    Folder {
        /// The folder.
        folder: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A file a glob names that does not read.
    #[error("{}: {source}", .file.display())]
    Read {
        /// The file.
        file: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A rule file's line that is no JSON object.
    #[error("{}: {source}", .file.display())]
    Rule {
        /// The rule file.
        file: PathBuf,
        /// Why the line is none.
        source: serde_json::Error,
    },
    /// A rule glob naming no file, so a check would pass without the owner's rules.
    #[error("--rules {0} matches no file: the check would pass without {owner}'s rules", owner = OWNER)]
    NoRules(String),
}

/// A sentence of text outside the records.
#[derive(Clone, Debug)]
pub struct Sentence {
    /// Where it stands: a file, `<repo>/<doc>`, or `rule <id>`.
    pub source: String,
    /// Where it holds.
    pub scope: Scope,
    /// The sentence.
    pub text: String,
    /// Its words.
    pub words: Words,
}

impl Sentence {
    /// The sentences of `text` with enough content words to compare, line by line, each split after `.`, `!` or `?`.
    pub fn split(source: &str, scope: &Scope, text: &str) -> Vec<Sentence> {
        let mut found = Vec::new();
        for line in text.py_lines() {
            let line = MARKUP.replace_all(line, " ");
            for piece in pieces(&line) {
                let words = Words::of(piece);
                if words.content().len() >= OVERLAP_MIN_WORDS {
                    found.push(Sentence {
                        source: source.to_owned(),
                        scope: scope.clone(),
                        text: piece.trim().to_owned(),
                        words,
                    });
                }
            }
        }
        found
    }
}

/// `line` split at each whitespace run after `.`, `!` or `?`.
fn pieces(line: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut from = 0;
    for run in SPACE.find_iter(line) {
        if line[..run.start()].ends_with(['.', '!', '?']) {
            found.push(&line[from..run.start()]);
            from = run.end();
        }
    }
    found.push(&line[from..]);
    found
}

/// One of the owner's rules, as a line of a rule file holds it; a file opens with a header line that is none.
#[derive(Deserialize)]
struct Rule {
    id: Option<String>,
    statement: Option<String>,
}

/// The text outside the records a check compares with: the owner's rules and the company's text.
#[derive(Clone, Debug, Default)]
pub struct Outside {
    /// The owner's rules, each id with its statement, in file order.
    rules: Vec<(String, String)>,
    /// The company's texts, each with its file.
    texts: Vec<(String, String)>,
}

impl Outside {
    /// The rules of the files the globs `rules` name, one JSON object a line, and the texts of those `texts` names;
    /// `~` is the home folder. A rule line that is no JSON object refuses.
    pub fn load(rules: &[String], texts: &[String]) -> Result<Outside, KnowledgeError> {
        let read = |file: &Path| {
            fs::read_to_string(file).map_err(|source| OutsideError::Read {
                file: file.to_path_buf(),
                source,
            })
        };
        let mut outside = Outside::default();
        for file in Glob::files_of_all(rules)? {
            for line in json_lines(&read(&file)?) {
                let rule: Rule = serde_json::from_str(line).map_err(|source| OutsideError::Rule {
                    file: file.clone(),
                    source,
                })?;
                if let (Some(id), Some(statement)) = (rule.id, rule.statement) {
                    outside.rules.push((id, statement));
                }
            }
        }
        for file in Glob::files_of_all(texts)? {
            outside.texts.push((file.to_string_lossy().into_owned(), read(&file)?));
        }
        Ok(outside)
    }

    /// The first of `globs` that names no file.
    pub fn unmatched(globs: &[String]) -> Result<Option<&String>, KnowledgeError> {
        for glob in globs {
            if Glob::new(glob)?.files()?.is_empty() {
                return Ok(Some(glob));
            }
        }
        Ok(None)
    }

    /// The ids of the owner's rules and of the company's decisions.
    pub fn citable(&self) -> BTreeSet<String> {
        let decisions = self.texts.iter().flat_map(|(_, text)| DECISION.captures_iter(text));
        self.rules
            .iter()
            .map(|(id, _)| id.clone())
            .chain(decisions.map(|c| c[1].to_owned()))
            .collect()
    }

    /// The sentences of every layer that is not a record: each checkout's docs, the owner's rules, the company's text.
    pub fn sentences(&self, checkouts: &IndexMap<String, Checkout>) -> Vec<Sentence> {
        let mut found = Vec::new();
        for (repo, checkout) in checkouts {
            for name in DOCS {
                if let Some(text) = checkout.read(name).filter(|t| !t.is_empty()) {
                    found.extend(Sentence::split(
                        &format!("{repo}/{name}"),
                        &Scope::Repo(repo.clone()),
                        &text,
                    ));
                }
            }
        }
        for (id, statement) in &self.rules {
            found.extend(Sentence::split(&format!("rule {id}"), &Scope::Company, statement));
        }
        for (file, text) in &self.texts {
            found.extend(Sentence::split(file, &Scope::Company, text));
        }
        found
    }
}

/// A glob over file paths: `*`, `?` and `[…]` match within one path part, `**` across parts, `{a,b}` either; a
/// leading `~` is the home folder.
struct Glob {
    /// What it matches, as a path.
    matcher: GlobMatcher,
    /// The folder of its parts before the first that holds a pattern.
    base: PathBuf,
    /// How many parts below `base` a match lies; none past a `**`.
    depth: Option<usize>,
}

impl Glob {
    /// The files each of `globs` names, each glob's sorted.
    fn files_of_all(globs: &[String]) -> Result<Vec<PathBuf>, OutsideError> {
        let mut found = Vec::new();
        for glob in globs {
            found.extend(Glob::new(glob)?.files()?);
        }
        Ok(found)
    }

    /// `glob`, its leading `~` read as the home folder.
    fn new(glob: &str) -> Result<Glob, OutsideError> {
        let text = match glob.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => {
                let home = Home::of_env().map_err(|source| OutsideError::NoHome {
                    glob: glob.to_owned(),
                    source,
                })?;
                format!("{}{rest}", home.path().display())
            }
            _ => glob.to_owned(),
        };
        let matcher = GlobBuilder::new(&text)
            .literal_separator(true)
            .build()
            .map_err(|source| OutsideError::Pattern {
                glob: glob.to_owned(),
                source,
            })?
            .compile_matcher();
        let parts: Vec<&str> = text.split('/').collect();
        let fixed = parts
            .iter()
            .position(|part| part.contains(['*', '?', '[', '{']))
            .unwrap_or(parts.len());
        let base = match parts[..fixed].join("/") {
            joined if joined.is_empty() && text.starts_with('/') => PathBuf::from("/"),
            joined => PathBuf::from(joined),
        };
        let below = &parts[fixed..];
        let depth = (!below.iter().any(|part| part.contains("**"))).then_some(below.len());
        Ok(Glob { matcher, base, depth })
    }

    /// The files it names, sorted; a folder on the way that does not list refuses.
    fn files(&self) -> Result<Vec<PathBuf>, OutsideError> {
        let mut found = Vec::new();
        match self.depth {
            Some(0) => found.extend(Some(self.base.clone()).filter(|path| path.is_file())),
            depth => self.walk(&self.base, depth, &mut found)?,
        }
        found.sort();
        Ok(found)
    }

    /// Adds to `found` each file under `folder`, at most `depth` parts down, that the glob matches. A linked folder is
    /// walked only to a bounded depth, so a link loop under `**` ends.
    fn walk(&self, folder: &Path, depth: Option<usize>, found: &mut Vec<PathBuf>) -> Result<(), OutsideError> {
        let at = if folder.as_os_str().is_empty() {
            Path::new(".")
        } else {
            folder
        };
        let unlisted = |source| OutsideError::Folder {
            folder: at.to_path_buf(),
            source,
        };
        let listing = match fs::read_dir(at) {
            Ok(listing) => listing,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(unlisted(e)),
        };
        for entry in listing {
            let entry = entry.map_err(unlisted)?;
            let path = folder.join(entry.file_name());
            if path.is_file() && self.matcher.is_match(&path) {
                found.push(path);
                continue;
            }
            let descend = match depth {
                Some(left) => left > 1 && path.is_dir(),
                None => entry.file_type().map_err(unlisted)?.is_dir(),
            };
            if descend {
                self.walk(&path, depth.map(|left| left - 1), found)?;
            }
        }
        Ok(())
    }
}
