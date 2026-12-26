//! A git repository on disk, read at a commit or as its working tree, and what re-reading a citation in it found.

use std::{
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    str::FromStr,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    Home,
    IfThere as _,
    OneLine as _,
    Repo,
    RunError,
    ShortSha as _,
    System,
};
use co_github::{
    Ancestry,
    Fork,
    Holds,
};
use indexmap::IndexMap;
use thiserror::Error;

use super::citation::Quote;

/// How long one git read may take before it counts as failed.
const GIT_DEADLINE: Duration = Duration::from_secs(60);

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
    /// A git that did not run or exited other than 0.
    #[error("{}: git {command}: {why}", path.display())]
    Unanswered {
        /// Where it ran.
        path: PathBuf,
        /// Its subcommand.
        command: String,
        /// What it said, or why it did not run.
        why: String,
    },
    /// A file or folder that is there and cannot be read.
    #[error("{} cannot be read: {why}", path.display())]
    Unreadable {
        /// The file or folder.
        path: PathBuf,
        /// Why.
        why: String,
    },
}

impl CheckoutError {
    fn unreadable(path: &Path, why: &io::Error) -> CheckoutError {
        CheckoutError::Unreadable {
            path: path.to_path_buf(),
            why: why.to_string(),
        }
    }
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

/// A path as a person writes it.
pub(crate) trait Written {
    /// It, a leading `~` or `~/` read as the home folder.
    fn at_home(&self) -> io::Result<PathBuf>;
}

impl Written for str {
    fn at_home(&self) -> io::Result<PathBuf> {
        match self.strip_prefix('~') {
            Some("") => Ok(Home::of_env()?.path().to_owned()),
            Some(rest) if rest.starts_with('/') => {
                Ok(Home::of_env()?.path().join(rest.trim_start_matches('/')))
            }
            _ => Ok(PathBuf::from(self)),
        }
    }
}

impl FromStr for Named {
    type Err = NamedError;

    fn from_str(spec: &str) -> Result<Named, NamedError> {
        let (repo, location) = spec.split_once('=').unwrap_or((spec, ""));
        let (path, at) = location.split_once('@').unwrap_or((location, ""));
        if repo.is_empty() || path.is_empty() {
            return Err(NamedError::Shape(spec.to_owned()));
        }
        let path = path.at_home().map_err(|source| NamedError::NoHome {
            spec: spec.to_owned(),
            source,
        })?;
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

    /// The commit a read names: the checkout's ref, else `HEAD`.
    fn rev(&self) -> &str {
        self.at.as_deref().unwrap_or("HEAD")
    }

    /// git with `args` in this folder, whatever it exited with.
    fn run(&self, args: &[&str]) -> Result<Done, CheckoutError> {
        self.ran(args)
            .map_err(|e| self.unanswered(args, e.to_string()))
    }

    fn unanswered(&self, args: &[&str], why: String) -> CheckoutError {
        CheckoutError::Unanswered {
            path: self.path.clone(),
            command: args.first().map(|a| (*a).to_owned()).unwrap_or_default(),
            why,
        }
    }

    /// git's standard output in this folder; a git that exits other than 0 is an error.
    pub(crate) fn answer(&self, args: &[&str]) -> Result<String, CheckoutError> {
        let done = self.run(args)?;
        if !done.succeeded() {
            return Err(self.unanswered(args, done.said()));
        }
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }

    /// git's standard output in this folder, when git exits 0.
    pub(crate) fn git(&self, args: &[&str]) -> Option<String> {
        match self.run(args) {
            Ok(done) => done
                .succeeded()
                .then(|| String::from_utf8_lossy(&done.stdout).into_owned()),
            Err(e) => {
                tracing::warn!(path = %self.path.display(), error = %e, "git gave no answer");
                None
            }
        }
    }

    /// The text of the file at `path`, relative to the folder; none when there is none.
    pub(crate) fn read(&self, path: &str) -> Result<Option<String>, CheckoutError> {
        let Some(at) = &self.at else {
            return Checkout::text(&self.path.join(path));
        };
        let shown = self.answer(&["show", &format!("{at}:./{path}")]);
        // `git show` fails alike for a path the commit lacks and for one it cannot read; the listing tells which.
        if shown.is_err()
            && self
                .answer(&["ls-tree", "--name-only", at, "--", path])?
                .is_empty()
        {
            return Ok(None);
        }
        shown.map(Some)
    }

    /// The text of the file at `path` on disk; none when no file is there.
    fn text(path: &Path) -> Result<Option<String>, CheckoutError> {
        let read = match fs::metadata(path) {
            Ok(meta) if !meta.is_file() => return Ok(None),
            Ok(_) => fs::read(path),
            Err(e) => Err(e),
        };
        match read {
            Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                Ok(None)
            }
            Err(e) => Err(CheckoutError::unreadable(path, &e)),
        }
    }

    /// Every file under the folder whose name ends in `suffix`, by its path relative to the folder, in path order; on
    /// disk, never a link.
    pub(crate) fn files(
        &self,
        suffix: &str,
    ) -> Result<IndexMap<String, String>, CheckoutError> {
        let mut files = IndexMap::new();
        let Some(at) = &self.at else {
            for entry in self
                .entries()?
                .into_iter()
                .filter(|entry| !entry.link && entry.file)
            {
                let Ok(rel) = entry.path.strip_prefix(&self.path) else {
                    continue;
                };
                let rel = rel.to_string_lossy().into_owned();
                if rel.ends_with(suffix)
                    && let Some(text) = Checkout::text(&entry.path)?
                {
                    files.insert(rel, text);
                }
            }
            return Ok(files);
        };
        let listed = self
            .git(&["ls-tree", "-r", "-z", "--name-only", at, "--", "."])
            .ok_or_else(|| CheckoutError::NoRef {
                at: at.clone(),
                path: self.path.clone(),
            })?;
        for path in listed
            .split('\0')
            .filter(|path| !path.is_empty() && path.ends_with(suffix))
        {
            files.insert(
                path.to_owned(),
                self.answer(&["show", &format!("{at}:./{path}")])?,
            );
        }
        Ok(files)
    }

    /// Every entry under the folder, links among them but never followed, in path order; none when it does not exist.
    pub(crate) fn entries(&self) -> Result<Vec<Entry>, CheckoutError> {
        let mut found = Vec::new();
        let mut folders = vec![self.path.clone()];
        while let Some(folder) = folders.pop() {
            let unreadable = |e: io::Error| CheckoutError::unreadable(&folder, &e);
            let Some(listing) = fs::read_dir(&folder).if_there().map_err(unreadable)?
            else {
                continue;
            };
            for entry in listing {
                let entry = entry.map_err(unreadable)?;
                let kind = entry.file_type().map_err(unreadable)?;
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
        Ok(found)
    }

    /// The commit this checkout reads, as 10 hex digits; empty when git names none.
    pub fn head(&self) -> String {
        self.git(&["rev-parse", "--short=10", self.rev()])
            .map(|out| out.trim().to_owned())
            .unwrap_or_default()
    }

    /// The commit `base` and `HEAD` share.
    pub(crate) fn merge_base(&self, base: &str) -> Result<String, CheckoutError> {
        match self.fork(base, "HEAD") {
            Ok(Fork::At(commit)) => Ok(commit),
            Ok(Fork::Apart | Fork::NotHere) => Err(CheckoutError::NoBase {
                base: base.to_owned(),
            }),
            Err(e) => Err(CheckoutError::Unanswered {
                path: self.path.clone(),
                command: "merge-base".to_owned(),
                why: e.to_string(),
            }),
        }
    }

    /// Whether `commit` is on the branch this checkout reads.
    pub fn has(&self, commit: &str) -> Verdict {
        match self.holds(self.rev(), commit) {
            Ok(Holds::Yes) => return Verdict::Ok,
            Ok(Holds::No | Holds::NotHere) => {}
            Err(e) => return Verdict::Unverified(format!("{}: {e}", self.path.display())),
        }
        Verdict::Stale(format!(
            "commit {} is not on {}",
            commit.short_sha(),
            self.rev()
        ))
    }

    /// Where `quote` stands now: on its line, on the nearest other line holding it, or nowhere. Whitespace runs read
    /// as one space on both sides.
    pub fn find(&self, quote: &Quote) -> Verdict {
        let text = match self.read(&quote.path) {
            Ok(Some(text)) => text,
            Ok(None) => return Verdict::Stale(format!("{} is gone", quote.path)),
            Err(e) => return Verdict::Unverified(e.to_string()),
        };
        let words = quote.quote.one_line();
        let nearest = text
            .lines()
            .enumerate()
            .filter(|(_, line)| line.one_line().contains(&words))
            .map(|(at, _)| at + 1)
            .min_by_key(|number| number.abs_diff(quote.line));
        match nearest {
            None => Verdict::Stale(format!(
                "{} no longer contains {:?}",
                quote.path, quote.quote
            )),
            Some(line) if line == quote.line => Verdict::Ok,
            Some(line) => Verdict::Moved { line },
        }
    }

    /// `owner/repo` of the checkout's origin on GitHub, lowercased, if it has one.
    pub fn origin(&self) -> Option<String> {
        let url = self.git(&["remote", "get-url", "origin"])?;
        Repo::of_remote(&url).map(String::from)
    }

    /// The top folder of the work tree holding this folder; none outside one.
    pub(crate) fn top(&self) -> Option<PathBuf> {
        let top = self.git(&["rev-parse", "--show-toplevel"])?;
        Some(PathBuf::from(top.trim())).filter(|p| !p.as_os_str().is_empty())
    }
}

impl Ancestry for Checkout {
    fn ran(&self, args: &[&str]) -> Result<Done, RunError> {
        let command = Command::git(args, GIT_DEADLINE)
            .cwd(&self.path)
            .env(Env::current().real().for_repo());
        System::default().run(&command)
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
