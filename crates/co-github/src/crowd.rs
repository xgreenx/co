//! Which open pull request of a repository a change is best joined with, and how many of them there may be.

use std::{
    cmp::Reverse,
    collections::BTreeSet,
    fmt,
    mem,
    str::FromStr,
};

use co_core::{
    Repo,
    RunRef,
};

use crate::{
    github::pull_request::OpenPull,
    mains::MainRow,
};

/// How the text of a pull request begins the line that names the red run on the main branch that it mends, by its link.
pub const MENDS: &str = "Mends:";

/// How the text of a pull request begins the line that says why its author can neither help an open one to its merge nor put
/// the change into one.
pub const WAITS: &str = "Waits:";

/// Why a request keeps apart from the others, as one line of its text says it: `Waits: each merges soon`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Apart {
    /// It mends this red run on the main branch.
    Mends(RunRef),
    /// Its author can neither help an open one to its merge nor put the change into one, for this reason.
    Waits(String),
}

/// A line that does not say why a request keeps apart.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is neither `{MENDS} <the link of a run>` nor `{WAITS} <why>`")]
pub struct ApartError(String);

impl FromStr for Apart {
    type Err = ApartError;

    fn from_str(line: &str) -> Result<Apart, ApartError> {
        let after = |label| line.trim().strip_prefix(label).map(str::trim);
        let why = || after(WAITS).filter(|why| !why.is_empty());
        // A link copied from a page may name a step of a job, `#step:3:1`.
        let run = || after(MENDS)?.split(['#', '?', ' ']).next()?.parse().ok();
        run()
            .map(Apart::Mends)
            .or_else(|| why().map(|why| Apart::Waits(why.to_owned())))
            .ok_or_else(|| ApartError(line.to_owned()))
    }
}

impl fmt::Display for Apart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Apart::Mends(run) => write!(f, "{MENDS} {run}"),
            Apart::Waits(why) => write!(f, "{WAITS} {why}"),
        }
    }
}

impl Apart {
    /// `text`, a request's, with this line: in place of the one of its kind that stands there, else as a paragraph of its own
    /// above the list of what the request took in.
    pub fn put_into(&self, text: &str) -> String {
        let same = |line: &str| {
            let had = line.parse::<Apart>().ok();
            had.is_some_and(|had| mem::discriminant(&had) == mem::discriminant(self))
        };
        let mut lines: Vec<String> = text.trim_end().lines().map(str::to_owned).collect();
        if let Some(had) = lines.iter_mut().find(|line| same(line)) {
            *had = self.to_string();
            return lines.join("\n") + "\n";
        }
        let list = lines.iter().position(|line| line == JOINED);
        let (above, list) = lines.split_at(list.unwrap_or(lines.len()));
        let parts = [&above.join("\n"), &self.to_string(), &list.join("\n")];
        let parts = parts.map(|part| part.trim_end());
        let parts: Vec<&str> =
            parts.into_iter().filter(|part| !part.is_empty()).collect();
        parts.join("\n\n") + "\n"
    }
}

/// The heading of the list of what a request took in, which stands at the end of its text. `co pr join` writes the list, and
/// GitHub keeps no other word of it.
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
    /// Each line of its text that says why it keeps apart.
    fn apart(&self) -> impl Iterator<Item = Apart> {
        self.text.lines().filter_map(|line| line.parse().ok())
    }

    /// Whether nothing goes in with it, nor it with another: it brings a version, or mends a red run.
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
        let after = |lead: &str| self.branch.and_then(|branch| branch.strip_prefix(lead));
        ["version-", "co-"]
            .into_iter()
            .filter_map(after)
            .any(number)
            || ["co-main-", "co-back-", "page-"]
                .into_iter()
                .filter_map(after)
                .any(commit)
    }

    /// Whether its text says why it needs a place of its own among the open ones.
    pub fn may_wait(&self) -> bool {
        self.closed() || self.apart().any(|one| matches!(one, Apart::Waits(_)))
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
    pub fn mends(&self) -> Option<RunRef> {
        self.apart().find_map(|one| match one {
            Apart::Mends(run) => Some(run),
            Apart::Waits(_) => None,
        })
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

    /// Whether it may take another in, by itself: not one of a fork, nor one that brings a version or mends a red run.
    pub fn takes_in(&self) -> bool {
        !self.fork && !self.change().closed()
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
    /// How many drafts there are at most beside them, whatever they are for and whoever opens them.
    pub most_drafts: usize,
    /// Whether a change goes into one of the same files or the same feature below those numbers too.
    pub same_files: bool,
    /// What one of them may hold.
    pub limits: JoinLimits,
}

/// What goes into one pull request at most, where the changes in it serve no feature in common.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JoinLimits {
    /// How many changes.
    pub changes: usize,
    /// How many points their rows have together.
    pub points: u32,
    /// How many lines a change has whose rows have no points.
    pub lines: u64,
}

impl Default for JoinLimits {
    /// That of a repository without a row.
    fn default() -> JoinLimits {
        JoinLimits {
            changes: MainRow::most_joined(),
            points: MainRow::most_points(),
            lines: MainRow::most_lines(),
        }
    }
}

impl From<&MainRow> for JoinLimits {
    fn from(row: &MainRow) -> JoinLimits {
        JoinLimits {
            changes: row.most_joined,
            points: row.most_points,
            lines: row.most_lines,
        }
    }
}

impl Few {
    /// For the repository `repo`, by its row of `rows`.
    pub fn of(rows: &[MainRow], repo: &Repo) -> Few {
        let row = rows.iter().find(|row| row.repo == *repo);
        Few {
            most: row.map_or(MainRow::most_ready(), |row| row.most_ready),
            most_drafts: row.map_or(MainRow::most_drafts(), |row| row.most_drafts),
            same_files: row.is_some_and(|row| row.same_files),
            limits: row.map(JoinLimits::from).unwrap_or_default(),
        }
    }
}
