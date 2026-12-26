//! What two commits differ by, told from the daemon's own copies of the repositories. GitHub's compare lists at most 300
//! files, leaves out long patches and takes from an hourly limit.

use std::{
    collections::HashMap,
    fmt::Debug,
    path::Path,
    sync::{
        Arc,
        Mutex,
        RwLock,
    },
    time::Duration,
};

use co_core::{
    Repo,
    Sha,
    Whole as _,
};

use super::Entered as _;
use crate::github::{
    Result,
    error::GitHubError,
    mirror::{
        Mirror,
        Mirrors,
    },
    pull_request::Compare,
};

/// How long a fetch may take: whoever compares in that repository waits for it.
const FETCH: Duration = Duration::from_secs(60);

/// Who tells of commits in place of the GitHub at hand.
pub trait TellsCompares: Debug + Send + Sync {
    /// The compare of the base and the head of `pair` in `repo`.
    fn compare(&self, repo: &Repo, pair: (&Sha, &Sha)) -> Result<Compare>;

    /// The same without the lines of any file.
    fn listed(&self, repo: &Repo, pair: (&Sha, &Sha)) -> Result<Compare>;

    /// Whether the history of `newer` holds `older`.
    fn holds(&self, repo: &Repo, newer: &Sha, older: &Sha) -> Result<bool>;

    /// The commit that the two of `pair` share.
    fn fork(&self, repo: &Repo, pair: (&Sha, &Sha)) -> Result<Sha>;

    /// The parents of `commit`, first parent first.
    fn parents(&self, repo: &Repo, commit: &Sha) -> Result<Vec<Sha>>;

    /// The commits that the head of `pair` holds and its base lacks, the oldest first.
    fn commits(&self, repo: &Repo, pair: (&Sha, &Sha)) -> Result<Vec<Sha>>;

    /// The text of each of `paths` of `repo` at `commit`; none for a file that is not there.
    fn texts(
        &self,
        repo: &Repo,
        commit: &Sha,
        paths: &[&str],
    ) -> Result<HashMap<String, Option<String>>>;
}

/// The copies of the repositories that commits are compared in. A copy that lacks one fetches it, once.
#[derive(Debug)]
pub struct Copies {
    /// Nobody else fetches into them.
    mirrors: Mirrors,
    /// One for each repository: a fetch may make its copy anew, so it waits for whoever reads it.
    turns: Mutex<HashMap<Repo, Arc<RwLock<()>>>>,
}

impl Copies {
    /// Those in `mirrors`, a folder of their own.
    pub fn of(mirrors: Mirrors) -> Copies {
        Copies {
            mirrors,
            turns: Mutex::default(),
        }
    }

    /// The compare of the base and the head of `pair` in `repo`.
    pub fn compared(&self, repo: &Repo, (base, head): (&Sha, &Sha)) -> Result<Compare> {
        self.told(repo, &[base, head], |copy| copy.compare(base, head))
    }

    /// What `read` makes of the copy of `repo`, by its git folder, the commit that the two of `pair` share and what the
    /// head changes since. The copy holds all three while it reads.
    pub fn reading<T>(
        &self,
        repo: &Repo,
        (base, head): (&Sha, &Sha),
        read: impl Fn(&Path, &Sha, &Compare) -> T,
    ) -> Result<T> {
        self.told(repo, &[base, head], |copy| {
            let Some(compare) = copy.compare(base, head)? else {
                return Ok(None);
            };
            let start = compare.merge_base.parse().map_err(|_| GitHubError::Shape {
                what: format!("the copy of {repo} for {base} and {head}"),
                answer: format!("{} is no commit", compare.merge_base),
            })?;
            Ok(Some(read(copy.git_dir(), &start, &compare)))
        })
    }

    /// What `tell` says of the commits `of` in the copy of `repo`, which fetches them once where `tell` finds one
    /// lacking.
    fn told<T>(
        &self,
        repo: &Repo,
        of: &[&Sha],
        tell: impl Fn(&Mirror<'_>) -> Result<Option<T>>,
    ) -> Result<T> {
        let turn = self.turns.enter().entry(repo.clone()).or_default().clone();
        let copy = self.mirrors.of(repo).within(FETCH);
        let reading = turn.read().whole();
        let held = tell(&copy)?;
        drop(reading);
        if let Some(told) = held {
            return Ok(told);
        }
        let fetching = turn.write().whole();
        // Whoever fetched before may have brought them.
        let brought = match tell(&copy)? {
            Some(told) => Some(told),
            None => {
                copy.hold(of)?;
                tell(&copy)?
            }
        };
        drop(fetching);
        brought.ok_or_else(|| {
            let of: Vec<&str> = of.iter().map(|one| one.as_str()).collect();
            GitHubError::Shape {
                what: format!("the copy of {repo} for {}", of.join(" and ")),
                answer: "it lacks one after a fetch of each".to_owned(),
            }
        })
    }
}

impl TellsCompares for Copies {
    fn compare(&self, repo: &Repo, pair: (&Sha, &Sha)) -> Result<Compare> {
        self.compared(repo, pair)
    }

    fn listed(&self, repo: &Repo, (base, head): (&Sha, &Sha)) -> Result<Compare> {
        self.told(repo, &[base, head], |copy| copy.listed(base, head))
    }

    fn holds(&self, repo: &Repo, newer: &Sha, older: &Sha) -> Result<bool> {
        self.told(repo, &[newer, older], |copy| copy.holds(newer, older))
    }

    fn fork(&self, repo: &Repo, (base, head): (&Sha, &Sha)) -> Result<Sha> {
        self.told(repo, &[base, head], |copy| copy.shared(base, head))
    }

    fn parents(&self, repo: &Repo, commit: &Sha) -> Result<Vec<Sha>> {
        self.told(repo, &[commit], |copy| copy.parents(commit))
    }

    fn commits(&self, repo: &Repo, (base, head): (&Sha, &Sha)) -> Result<Vec<Sha>> {
        self.told(repo, &[base, head], |copy| copy.commits(base, head))
    }

    fn texts(
        &self,
        repo: &Repo,
        commit: &Sha,
        paths: &[&str],
    ) -> Result<HashMap<String, Option<String>>> {
        self.told(repo, &[commit], |copy| copy.texts(commit, paths))
    }
}
