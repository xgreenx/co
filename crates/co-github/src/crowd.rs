//! Which open pull request of a repository a change is best joined with, and how many of them there may be.

use std::{
    cmp::Reverse,
    collections::BTreeSet,
    fmt,
};

use co_core::Repo;

use crate::{
    github::pull_request::OpenPull,
    mains::MainRow,
};

/// How the text of a pull request begins the line that says why it is joined with no other.
pub const ALONE: &str = "Alone:";

/// How the text of a pull request begins the line that names the red run on the main branch that it mends, by its link.
pub const MENDS: &str = "Mends:";

/// How the text of a pull request begins the line that says why its author can neither help an open one to its merge nor put
/// the change into one.
pub const WAITS: &str = "Waits:";

/// The heading of the list of what a request took in, which stands at the end of its text.
pub const JOINED: &str = "**Joined**";

/// How a request's list of what it took in names, at the end of a line, a branch that had no request of its own.
#[derive(Clone, Copy, Debug)]
pub struct FromBranch<'b>(pub &'b str);

impl fmt::Display for FromBranch<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, ", from the branch `{}`", self.0)
    }
}

/// From how many changed lines on a pull request takes another in only where no small one can. The time from ready to merged
/// grows up to about there, to three times that of a small one.
const LARGE: u64 = 500;

/// A change that is to be reviewed.
#[derive(Clone, Copy, Debug)]
pub struct Change<'a> {
    /// Its pull request, where one is open.
    pub own: Option<&'a OpenPull>,
    /// Its branch; none where that is not known.
    pub branch: Option<&'a str>,
    /// The paths it changes.
    pub files: &'a [String],
    /// The text of its pull request.
    pub text: &'a str,
}

impl Change<'_> {
    /// What its text says in a line that begins with `label`; none where nothing follows it.
    fn says(&self, label: &str) -> Option<&str> {
        let said = |line| str::trim(line).strip_prefix(label).map(str::trim);
        self.text
            .lines()
            .filter_map(said)
            .find(|said| !said.is_empty())
    }

    /// Whether its text says why it goes into no other.
    pub fn alone(&self) -> bool {
        self.says(ALONE).is_some() || self.closed()
    }

    /// Whether nothing else goes in with it, as a draft too: it brings a version, or mends a red run.
    pub fn closed(&self) -> bool {
        self.brings_version() || self.mends().is_some()
    }

    /// Whether its merge brings a version, of the page too, which goes live or out by itself. The calls that open such a request
    /// name its branch: `version-0.12.0`, `co-0.12.0`, `co-main-01aeabd0`, `co-back-01aeabd0` or `page-01aeabd`.
    pub fn brings_version(&self) -> bool {
        let number = |name: &str| {
            let parts: Vec<&str> = name.split('.').collect();
            let is_number = |part: &&str| {
                !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())
            };
            parts.len() == 3 && parts.iter().all(is_number)
        };
        let commit =
            |name: &str| name.len() >= 7 && name.bytes().all(|b| b.is_ascii_hexdigit());
        let Some((what, name)) = self.branch.and_then(|branch| branch.split_once('-'))
        else {
            return false;
        };
        match (what, name.split_once('-')) {
            ("co", Some(("main" | "back", rev))) => commit(rev),
            ("co" | "version", None) => number(name),
            ("page", None) => commit(name),
            _ => false,
        }
    }

    /// Whether its text says why it needs a place of its own among the open ones.
    pub fn may_wait(&self) -> bool {
        self.alone() || self.says(WAITS).is_some()
    }

    /// Whether its text names `branch` among what it took in.
    pub fn took_in(&self, branch: &str) -> bool {
        let from = FromBranch(branch).to_string();
        self.text
            .lines()
            .any(|line| line.trim_end().ends_with(&from))
    }

    /// How many others it took in, by the list in its text.
    pub fn joined(&self) -> usize {
        let list = self.text.split_once(JOINED).map_or("", |(_, list)| list);
        let entries = list.lines().filter(|line| line.starts_with("- "));
        entries.count()
    }

    /// The run that it mends, by the link in its text.
    pub fn mends(&self) -> Option<&str> {
        self.says(MENDS)
    }

    /// The paths of `other` that it changes too.
    pub fn shares<'o>(&self, other: &'o OpenPull) -> Vec<&'o str> {
        let own = |path: &&String| self.files.contains(path);
        other.files.iter().filter(own).map(String::as_str).collect()
    }

    /// Whether at least half of the files of the smaller of the two are files of the other too. One file alone counts only
    /// between two small ones: many changes share a file that wires the program up.
    pub fn overlaps(&self, other: &OpenPull) -> bool {
        let (own, others) = (self.files.len(), other.files.len());
        let shared = self.shares(other).len();
        let counts = shared > 1 || shared == 1 && own.max(others) <= 2;
        counts && 2 * shared >= own.min(others)
    }

    /// How many of its folders `other` changes files in.
    fn folders(&self, other: &OpenPull) -> usize {
        let of = |files: &[String]| -> BTreeSet<String> {
            let folder = |path: &String| {
                path.rsplit_once('/').map(|(folder, _)| folder.to_owned())
            };
            files.iter().filter_map(folder).collect()
        };
        of(self.files).intersection(&of(&other.files)).count()
    }

    /// The one of `others` that it is best joined with: the one that shares the most files, then the most folders, the
    /// oldest first.
    pub fn nearest<'o>(&self, others: &[&'o OpenPull]) -> Option<&'o OpenPull> {
        others.iter().copied().max_by_key(|one| {
            (
                self.shares(one).len(),
                self.folders(one),
                Reverse(one.opened),
            )
        })
    }
}

impl OpenPull {
    /// Whether it takes one of the places of its repository: a draft has none until it is ready.
    pub fn takes_place(&self) -> bool {
        !self.draft && !self.fork
    }

    /// Whether it may take another in, by itself: not one of a fork, nor one that stands alone. A draft that says why it
    /// does is read by nobody yet, so it takes in what comes unless it brings a version or mends a red run.
    pub fn takes_in(&self) -> bool {
        let change = self.change();
        let closed = match self.draft {
            true => change.closed(),
            false => change.alone(),
        };
        !self.fork && !closed
    }

    /// Whether it is so large that a small one is joined first.
    pub fn is_large(&self) -> bool {
        self.lines >= LARGE
    }

    /// It as a change.
    pub fn change(&self) -> Change<'_> {
        Change {
            own: Some(self),
            branch: Some(&self.branch),
            files: &self.files,
            text: &self.body,
        }
    }
}

/// How the ready pull requests of a repository are kept few.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Few {
    /// How many of them are ready at most.
    pub most: usize,
    /// How many drafts there are at most beside them.
    pub most_drafts: usize,
    /// How many points the rows of one of them have together at most, where several changes go into it.
    pub most_points: u32,
}

impl Few {
    /// For the repository `repo`, by its row of `rows`.
    pub fn of(rows: &[MainRow], repo: &Repo) -> Few {
        let row = rows.iter().find(|row| row.repo == *repo);
        Few {
            most: row.map_or(MainRow::most_ready(), |row| row.most_ready),
            most_drafts: row.map_or(MainRow::most_drafts(), |row| row.most_drafts),
            most_points: row.map_or(MainRow::most_points(), |row| row.most_points),
        }
    }
}
