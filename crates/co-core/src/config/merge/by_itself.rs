//! Which repositories merge a complete line by themselves, and which changes stay a person's: approvals.toml's
//! `[gate.merge.self]`.

use jiff::SignedDuration;
use serde::Deserialize;
use thiserror::Error;

use super::{Changed, MergeTable};
use crate::config::{ConfigError, PathRule, Routing};
use crate::globs::Globs;
use crate::subject::Repo;

/// The table. Without it nothing merges by itself.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SelfMerges {
    repos: Vec<Repo>,
    /// Those of `repos` in which the settings check of the merge stands for a check on GitHub, where GitHub requires none.
    #[serde(default)]
    settings_check: Vec<Repo>,
    /// The importances of routing.toml that a person merges.
    by_hand: Vec<String>,
    /// The paths that a person merges whatever their importance.
    by_hand_paths: Globs,
    /// How long a request rests before it merges, such as `5m`: until then a member can still hold it.
    #[serde(default)]
    wait: SignedDuration,
    /// The jobs whose failure on the default branch keeps only some requests.
    #[serde(default)]
    after_merge: Vec<AfterMerge>,
    /// The path rules of `by_hand`; none before the table is read beside routing.toml.
    #[serde(skip)]
    rules: Option<Vec<PathRule>>,
}

/// Jobs that run on the default branch alone, once a request is merged, and the files they test.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AfterMerge {
    repo: Repo,
    /// The jobs, by their whole names.
    jobs: Vec<String>,
    paths: Globs,
}

/// What leaves a change to a person.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ByHand {
    /// The table does not name the repository.
    #[error("[gate.merge.self] does not name {0}")]
    Repo(Repo),
    /// The table was read without routing.toml.
    #[error("the paths of [gate.merge.self]'s by_hand are not known")]
    Unrouted,
    /// Nothing tells what it changes.
    #[error("GitHub does not list every file it changes")]
    Unlisted,
    /// The importance its team lead gave it.
    #[error("it is tagged {0}")]
    Tagged(String),
    /// The importance of one of its paths.
    #[error("{path} is {importance}")]
    Importance {
        /// The path.
        path: String,
        /// Its importance.
        importance: String,
    },
    /// One of its paths.
    #[error("{0} is one of by_hand_paths")]
    Path(String),
}

impl SelfMerges {
    /// The path rules of its importances, from `routing`. An error for an importance that is not there, and for a
    /// repository of `settings_check` that merges nothing by itself.
    fn route(&mut self, routing: &Routing) -> Result<(), ConfigError> {
        let idle = self.settings_check.iter().filter(|repo| !self.repos.contains(repo));
        let idle: Vec<String> = idle.map(ToString::to_string).collect();
        if !idle.is_empty() {
            return Err(ConfigError::Unknown {
                what: "[gate.merge.self] settings_check repository",
                named: idle,
                known: self.repos.iter().map(ToString::to_string).collect(),
            });
        }
        let unknown = self
            .by_hand
            .iter()
            .filter(|name| !routing.importance.contains_key(*name));
        let unknown: Vec<String> = unknown.cloned().collect();
        if !unknown.is_empty() {
            return Err(ConfigError::Unknown {
                what: "[gate.merge.self] by_hand importance",
                named: unknown,
                known: routing.importance.keys().cloned().collect(),
            });
        }
        let rules = routing
            .paths
            .iter()
            .filter(|rule| self.by_hand.contains(&rule.importance));
        self.rules = Some(rules.cloned().collect());
        Ok(())
    }

    /// What leaves a change of `files` in `repo`, tagged with `tags`, to a person; none where it may merge by itself.
    fn by_hand<'t>(
        &self,
        repo: &Repo,
        files: &[Changed<'_>],
        tags: impl IntoIterator<Item = &'t str>,
    ) -> Option<ByHand> {
        if !self.repos.contains(repo) {
            return Some(ByHand::Repo(repo.clone()));
        }
        let Some(rules) = &self.rules else {
            return Some(ByHand::Unrouted);
        };
        if files.is_empty() {
            return Some(ByHand::Unlisted);
        }
        let mut tags = tags.into_iter();
        if let Some(tag) = tags.find(|tag| self.by_hand.iter().any(|name| name == tag)) {
            return Some(ByHand::Tagged(tag.to_owned()));
        }
        files.iter().flat_map(Changed::paths).find_map(|path| {
            let rule = rules.iter().find(|rule| rule.matches(repo.as_str(), path));
            let important = rule.map(|rule| ByHand::Importance {
                path: path.to_owned(),
                importance: rule.importance.clone(),
            });
            important.or_else(|| self.by_hand_paths.holds(path).then(|| ByHand::Path(path.to_owned())))
        })
    }
}

impl AfterMerge {
    /// Whether it says that `job` of `repo` tests none of `files`. Files that nobody lists may be any.
    fn spares(&self, repo: &Repo, job: &str, files: &[Changed<'_>]) -> bool {
        let tests = || files.iter().flat_map(Changed::paths).any(|path| self.paths.holds(path));
        self.repo == *repo && self.jobs.iter().any(|name| name == job) && !files.is_empty() && !tests()
    }
}

impl MergeTable {
    /// The repositories whose complete merge lines may merge by themselves.
    pub fn by_itself(&self) -> &[Repo] {
        self.by_itself.as_ref().map_or(&[], |table| &table.repos)
    }

    /// Whether the settings check of a merge into `repo` stands for a check on GitHub, where GitHub requires none.
    pub fn takes_settings_check(&self, repo: &Repo) -> bool {
        let table = self.by_itself.as_ref();
        table.is_some_and(|table| table.settings_check.contains(repo))
    }

    /// How long after its line, and after the last verdict on it, a request merges by itself at the earliest.
    pub fn wait_by_itself(&self) -> SignedDuration {
        self.by_itself.as_ref().map_or(SignedDuration::ZERO, |table| table.wait)
    }

    /// Whether a change of `files` may merge by itself while `job` is red on the default branch of `repo`: the job runs
    /// after a merge alone, and tests none of them.
    pub fn spares(&self, repo: &Repo, job: &str, files: &[Changed<'_>]) -> bool {
        let table = self.by_itself.as_ref();
        table.is_some_and(|table| table.after_merge.iter().any(|row| row.spares(repo, job, files)))
    }

    /// Reads the table's importances beside `routing`.
    pub(crate) fn route_by_itself(&mut self, routing: &Routing) -> Result<(), ConfigError> {
        self.by_itself.as_mut().map_or(Ok(()), |table| table.route(routing))
    }

    /// What leaves a change of `files` in `repo`, tagged with the importances `tags`, to a person, both names of a renamed
    /// file counted; none where a complete line merges by itself.
    pub fn by_hand<'t>(
        &self,
        repo: &Repo,
        files: &[Changed<'_>],
        tags: impl IntoIterator<Item = &'t str>,
    ) -> Option<ByHand> {
        match &self.by_itself {
            Some(table) => table.by_hand(repo, files, tags),
            None => Some(ByHand::Repo(repo.clone())),
        }
    }
}
