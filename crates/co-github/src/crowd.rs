//! Which open pull request of a repository a change is best joined with, and how many of them there may be.

use std::{
    cmp::Reverse,
    collections::BTreeSet,
    fmt,
};

use co_core::{
    At,
    PullRequestRef,
    Repo,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::{
    github::{
        GitHub,
        error::GitHubError,
        pull_request::{
            Ci,
            OpenPull,
            Outcome,
        },
    },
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

/// How long nobody pushed to a draft whose checks passed before it counts as finished.
const RESTS: SignedDuration = SignedDuration::from_mins(10);

/// From how many changed lines on a pull request takes another in only where no small one can. The time from ready to merged
/// grows up to about there, to three times that of a small one.
const LARGE: u64 = 500;

/// A change that is to be reviewed.
#[derive(Clone, Copy, Debug)]
pub struct Change<'a> {
    /// Its pull request, where one is open.
    pub own: Option<&'a OpenPull>,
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

    /// Whether its text says why it stands alone, or which red run it mends.
    pub fn alone(&self) -> bool {
        self.says(ALONE).or_else(|| self.mends()).is_some()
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

    /// The one of `others` that it is best joined with: the one that shares the most files, then the most folders, one
    /// that is ready before a draft, the oldest first.
    pub fn nearest<'o>(&self, others: &[&'o OpenPull]) -> Option<&'o OpenPull> {
        others.iter().copied().max_by_key(|one| {
            (
                self.shares(one).len(),
                self.folders(one),
                !one.draft,
                Reverse(one.opened),
            )
        })
    }
}

impl OpenPull {
    /// The open ones of `repo`, as [`GitHub::open_pulls`] tells them. Of a draft whose head shows no red check, the checks
    /// that test it are read too: a workflow that leaves drafts out passes on one without a test.
    pub fn of(github: &impl GitHub, repo: &Repo) -> Result<Vec<OpenPull>, GitHubError> {
        let mut open = github.open_pulls(repo)?;
        let passed = open.iter().filter(|one| one.draft && one.passed.is_some());
        let drafts: Vec<PullRequestRef> = passed.map(|one| one.pr.clone()).collect();
        if drafts.is_empty() {
            return Ok(open);
        }
        let checks = github.checks(&drafts)?.whole()?;
        for one in open.iter_mut().filter(|one| one.draft) {
            let tested = |ci: &Ci| ci.outcome() == Some(Outcome::Passed);
            one.passed
                .take_if(|_| !checks.get(&one.pr).is_some_and(tested));
        }
        Ok(open)
    }

    /// Whether it is ready, or a draft that is finished at `now`: its checks passed and nobody pushed to it for a while.
    pub fn done(&self, now: Timestamp) -> bool {
        let rested = At::from(now - RESTS);
        !self.draft || self.passed.is_some_and(|since| since <= rested)
    }

    /// Whether it may take another in, by itself: not one of a fork, or one that stands alone.
    pub fn takes_in(&self) -> bool {
        !self.fork && !self.change().alone()
    }

    /// Whether it is so large that a small one is joined first.
    pub fn is_large(&self) -> bool {
        self.lines >= LARGE
    }

    /// It as a change.
    pub fn change(&self) -> Change<'_> {
        Change {
            own: Some(self),
            files: &self.files,
            text: &self.body,
        }
    }
}

/// How the ready pull requests of a repository are kept few.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Few {
    /// The branch they merge into.
    pub base: String,
    /// How many of them are ready or finished drafts at most.
    pub most: usize,
    /// How many points the rows of one of them have together at most, where several changes go into it.
    pub most_points: u32,
}

impl Few {
    /// For the repository `repo`, by its row of `rows`.
    pub fn of(rows: &[MainRow], repo: &str) -> Few {
        let row = rows
            .iter()
            .find(|row| row.repo.as_str().eq_ignore_ascii_case(repo));
        Few {
            base: row.map_or_else(|| "main".to_owned(), |row| row.branch.clone()),
            most: row.map_or(MainRow::most_ready(), |row| row.most_ready),
            most_points: row.map_or(MainRow::most_points(), |row| row.most_points),
        }
    }
}
