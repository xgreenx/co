//! A git repository on disk, read at a commit or as its working tree, and what re-reading a citation in it found.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::LazyLock;
use std::time::Duration;

use co_core::{Command, CommandRunner, Env, Home, PyLines, System};
use indexmap::IndexMap;
use regex::Regex;
use thiserror::Error;

use super::citation::Quote;

/// How long one git read may take before it counts as failed.
const GIT_DEADLINE: Duration = Duration::from_secs(60);

static REMOTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"github\.com[:/]([\w.-]+)/([\w.-]+?)(?:\.git)?/?$").expect("a valid pattern"));

/// Why a knowledge root or its history cannot be read.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum CheckoutError {
    /// The ref the root is read at is none of its repository's.
    #[error("{at} is not a ref of {}", path.display())]
    NoRef {
        /// The ref.
        at: String,
        /// The repository.
        path: PathBuf,
    },
    /// The base a change is measured from names no ref, or no commit shared with `HEAD`.
    #[error("`{base}`: no such ref here, or no commit shared with HEAD")]
    NoBase {
        /// The base as given.
        base: String,
    },
}

/// Why a command line's checkout is not `owner/repo=path[@ref]`.
#[derive(Debug, Error)]
pub enum NamedError {
    /// No repository or no path.
    #[error("checkout {0:?} is not owner/repo=path[@ref]")]
    Shape(String),
    /// A path starting `~` with no home folder to read it as.
    #[error("checkout {spec:?}: no home folder: {source}")]
    NoHome {
        /// The checkout as given.
        spec: String,
        /// Why the home folder is unknown.
        source: io::Error,
    },
}

/// A file's text, with its path relative to the root it was read under.
#[derive(Clone, Copy, Debug)]
pub struct FileText<'a> {
    /// The path, relative to the root.
    pub path: &'a str,
    /// The text.
    pub text: &'a str,
}

/// What re-reading a citation found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The commit is on the branch, or the quote stands on its cited line.
    Ok,
    /// The quote stands on another line now, the nearest to the cited one.
    Moved {
        /// The line it stands on now.
        line: usize,
    },
    /// The cited line or commit is gone, and why.
    Stale(String),
    /// Nothing here can check it, and why.
    Unverified(String),
}

impl Verdict {
    /// Whether the citation no longer holds.
    pub fn blocks(&self) -> bool {
        matches!(self, Verdict::Stale(_))
    }
}

/// A git repository on disk, read at a commit or, without one, as its working tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout {
    path: PathBuf,
    at: Option<String>,
}

/// A checkout a command line names, `owner/repo=path[@ref]`, with the repository it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// The repository, `owner/repo` lowercased.
    pub repo: String,
    /// Where it is, and at which ref.
    pub checkout: Checkout,
}

impl FromStr for Named {
    type Err = NamedError;

    fn from_str(spec: &str) -> Result<Named, NamedError> {
        let (repo, location) = spec.split_once('=').unwrap_or((spec, ""));
        let (path, at) = location.split_once('@').unwrap_or((location, ""));
        if repo.is_empty() || path.is_empty() {
            return Err(NamedError::Shape(spec.to_owned()));
        }
        let path = match path.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => Home::of_env()
                .map_err(|source| NamedError::NoHome {
                    spec: spec.to_owned(),
                    source,
                })?
                .path()
                .join(rest.trim_start_matches('/')),
            _ => PathBuf::from(path),
        };
        Ok(Named {
            repo: repo.to_lowercase(),
            checkout: Checkout {
                path,
                at: (!at.is_empty()).then(|| at.to_owned()),
            },
        })
    }
}

impl Checkout {
    /// The working tree at `path`.
    pub fn on_disk(path: impl Into<PathBuf>) -> Checkout {
        Checkout {
            path: path.into(),
            at: None,
        }
    }

    /// The repository at `path` as committed at `at`.
    pub fn at(path: impl Into<PathBuf>, at: impl Into<String>) -> Checkout {
        Checkout {
            path: path.into(),
            at: Some(at.into()),
        }
    }

    /// The folder.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The commit a read names: the checkout's ref, else `HEAD`.
    fn rev(&self) -> &str {
        self.at.as_deref().unwrap_or("HEAD")
    }

    /// git's standard output in this folder, when git exits 0.
    pub(crate) fn git(&self, args: &[&str]) -> Option<String> {
        let argv = std::iter::once("git").chain(args.iter().copied()).map(str::to_owned);
        let command = Command::new(argv, GIT_DEADLINE)
            .cwd(&self.path)
            .env(Env::current().real().for_repo());
        match System::default().run(&command) {
            Ok(done) if done.succeeded() => Some(String::from_utf8_lossy(&done.stdout).into_owned()),
            Ok(_) => None,
            Err(e) => {
                tracing::warn!(path = %self.path.display(), error = %e, "git gave no answer");
                None
            }
        }
    }

    /// The text of the file at `path`, relative to the folder; none when there is none.
    pub(crate) fn read(&self, path: &str) -> Option<String> {
        match &self.at {
            None => {
                let file = self.path.join(path);
                file.is_file()
                    .then(|| fs::read(&file).ok())
                    .flatten()
                    .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            }
            Some(at) => self.git(&["show", &format!("{at}:./{path}")]),
        }
    }

    /// Every file under the folder whose name ends in `suffix`, by its path relative to the folder, in path order; on
    /// disk, never a link.
    pub(crate) fn files(&self, suffix: &str) -> Result<IndexMap<String, String>, CheckoutError> {
        let Some(at) = &self.at else {
            return Ok(self
                .entries()
                .into_iter()
                .filter(|entry| !entry.link && entry.file)
                .filter_map(|entry| {
                    let rel = entry.path.strip_prefix(&self.path).ok()?.to_string_lossy().into_owned();
                    rel.ends_with(suffix).then(|| {
                        let text = fs::read(&entry.path).map(|b| String::from_utf8_lossy(&b).into_owned());
                        (rel, text.unwrap_or_default())
                    })
                })
                .collect());
        };
        let listed = self
            .git(&["ls-tree", "-r", "-z", "--name-only", at, "--", "."])
            .ok_or_else(|| CheckoutError::NoRef {
                at: at.clone(),
                path: self.path.clone(),
            })?;
        Ok(listed
            .split('\0')
            .filter(|path| !path.is_empty() && path.ends_with(suffix))
            .map(|path| (path.to_owned(), self.read(path).unwrap_or_default()))
            .collect())
    }

    /// Every entry under the folder, links among them but never followed, in path order.
    pub(crate) fn entries(&self) -> Vec<Entry> {
        let mut found = Vec::new();
        let mut folders = vec![self.path.clone()];
        while let Some(folder) = folders.pop() {
            let listing = match fs::read_dir(&folder) {
                Ok(listing) => listing,
                Err(e) => {
                    tracing::warn!(folder = %folder.display(), error = %e, "folder unreadable: skipped");
                    continue;
                }
            };
            for entry in listing.flatten() {
                let Ok(kind) = entry.file_type() else { continue };
                if kind.is_dir() {
                    folders.push(entry.path());
                }
                found.push(Entry {
                    path: entry.path(),
                    link: kind.is_symlink(),
                    file: kind.is_file(),
                });
            }
        }
        found.sort_by(|a, b| a.path.cmp(&b.path));
        found
    }

    /// The commit this checkout reads, as 10 hex digits; empty when git names none.
    pub fn head(&self) -> String {
        self.git(&["rev-parse", "--short=10", self.rev()])
            .map(|out| out.trim().to_owned())
            .unwrap_or_default()
    }

    /// The commit `base` and `HEAD` share.
    pub(crate) fn merge_base(&self, base: &str) -> Result<String, CheckoutError> {
        self.git(&["merge-base", base, "HEAD"])
            .map(|out| out.trim().to_owned())
            .ok_or_else(|| CheckoutError::NoBase { base: base.to_owned() })
    }

    /// Whether `commit` is on the branch this checkout reads.
    pub fn has(&self, commit: &str) -> Verdict {
        if self.git(&["merge-base", "--is-ancestor", commit, self.rev()]).is_some() {
            return Verdict::Ok;
        }
        let short: String = commit.chars().take(10).collect();
        Verdict::Stale(format!("commit {short} is not on {}", self.rev()))
    }

    /// Where `quote` stands now: on its line, on the nearest other line holding it, or nowhere. Whitespace runs read
    /// as one space on both sides.
    pub fn find(&self, quote: &Quote) -> Verdict {
        let Some(text) = self.read(&quote.path) else {
            return Verdict::Stale(format!("{} is gone", quote.path));
        };
        let words = squeezed(&quote.quote);
        let nearest = text
            .py_lines()
            .into_iter()
            .enumerate()
            .filter(|(_, line)| squeezed(line).contains(&words))
            .map(|(at, _)| at + 1)
            .min_by_key(|number| number.abs_diff(quote.line));
        match nearest {
            None => Verdict::Stale(format!("{} no longer contains {:?}", quote.path, quote.quote)),
            Some(line) if line == quote.line => Verdict::Ok,
            Some(line) => Verdict::Moved { line },
        }
    }

    /// `owner/repo` of the checkout's origin on GitHub, lowercased, if it has one.
    pub fn origin(&self) -> Option<String> {
        let url = self.git(&["remote", "get-url", "origin"]).unwrap_or_default();
        let found = REMOTE.captures(url.trim())?;
        Some(format!("{}/{}", &found[1], &found[2]).to_lowercase())
    }

    /// The top folder of the work tree holding this folder; none outside one.
    pub(crate) fn top(&self) -> Option<PathBuf> {
        let top = self.git(&["rev-parse", "--show-toplevel"])?;
        Some(PathBuf::from(top.trim())).filter(|p| !p.as_os_str().is_empty())
    }
}

/// An entry under a checkout's folder.
#[derive(Debug)]
pub(crate) struct Entry {
    /// Its path.
    pub(crate) path: PathBuf,
    /// Whether it is a link.
    pub(crate) link: bool,
    /// Whether it is a plain file.
    pub(crate) file: bool,
}

/// `text` with each whitespace run read as one space, and none at either end.
fn squeezed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
