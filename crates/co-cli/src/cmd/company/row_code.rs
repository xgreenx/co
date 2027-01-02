//! The command that prints the code a row begins on.

use std::{
    fmt,
    path::{
        Component,
        Path,
        PathBuf,
    },
};

use co_core::{
    ChangeName,
    CodeAt,
    NamesChange as _,
    PullRequestRef,
    Repo,
    Sha,
};
use co_review::state::OpenRequest;
use co_store::{
    Row,
    task::Task,
};

use crate::cmd::init::quoted;

/// How many paths are named; the rest are counted.
const NAMED: usize = 12;

/// The files and folders of a repository that rows name, at the commit that their work goes on from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RowCode {
    /// The co that the rows' member runs.
    co: PathBuf,
    repo: Repo,
    at: GoesOn,
    /// Their paths, each once, a folder before a pattern with a `/` at its end.
    paths: Vec<String>,
}

/// Where the work on rows goes on from.
#[derive(Clone, Debug, PartialEq, Eq)]
enum GoesOn {
    /// The head of their open request.
    Head(Sha),
    /// The default branch, as they have no open request there.
    Newest,
    /// The default branch too, since nobody knows the head of their open request now.
    Unknown(PullRequestRef),
}

impl RowCode {
    /// Those that `rows` of `task` name in the first repository of their files cells, since a call reads one, at the head of
    /// their request there: one of `changes`, of which the daemon tells by `open`. None where they name no path.
    pub(crate) fn of<'r>(
        (task, rows): (&Task, impl IntoIterator<Item = &'r Row>),
        (changes, open): (&[&ChangeName], &[OpenRequest]),
        co: PathBuf,
    ) -> Option<RowCode> {
        let mut first: Option<Repo> = None;
        let mut paths: Vec<String> = Vec::new();
        for row in rows {
            let repos = task.works_in(row);
            for (within, path) in row.paths_in(&repos) {
                let Some(path) = Self::typed(&path) else {
                    continue;
                };
                let mut repos = repos.iter();
                let Some(repo) =
                    repos.find(|repo| within.as_deref() == Some(repo.name()))
                else {
                    continue;
                };
                let is_first = first.get_or_insert_with(|| repo.clone()) == repo;
                if is_first && !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
        let repo = first?;
        let mut there = open.iter().filter(|one| one.request.repo == repo);
        let mut requests = changes.iter().filter_map(|change| change.pull_request());
        let at = match there.find_map(|one| one.head.clone()) {
            Some(head) => GoesOn::Head(head),
            None => requests
                .find(|request| request.repo == repo)
                .map_or(GoesOn::Newest, |request| GoesOn::Unknown(request.clone())),
        };
        Some(RowCode {
            co,
            repo,
            at,
            paths,
        })
    }

    /// The path `named` as `co code` takes it: without the dot that ends a sentence, and of a pattern the folder before it,
    /// whose `/` tells it from the name of a function. None for a pattern below no folder, and for what is no path within a
    /// repository.
    fn typed(named: &str) -> Option<String> {
        let named = named.trim_end_matches('.');
        let path = match named.split_once('*') {
            Some((before, _)) => &before[..=before.rfind('/')?],
            None => named,
        };
        let mut parts = Path::new(path).components();
        let is_within = parts.all(|part| matches!(part, Component::Normal(_)));
        (is_within && !path.starts_with('-')).then(|| path.to_owned())
    }
}

impl fmt::Display for RowCode {
    /// The command as a shell takes it, how many paths it leaves out, and whether it reads another commit than it should.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let at = match &self.at {
            GoesOn::Head(head) => head.as_str(),
            GoesOn::Newest | GoesOn::Unknown(_) => CodeAt::NEWEST,
        };
        write!(f, "`{} code --at {}@{at}", quoted(&self.co), self.repo)?;
        for path in self.paths.iter().take(NAMED) {
            write!(f, " {}", quoted(Path::new(path)))?;
        }
        f.write_str("`")?;
        match self.paths.len().saturating_sub(NAMED) {
            0 => {}
            more => write!(f, ", and {more} more that the row names")?,
        }
        match &self.at {
            GoesOn::Unknown(request) => write!(
                f,
                ". It reads the default branch, as the head of {request} is not known now"
            ),
            GoesOn::Head(_) | GoesOn::Newest => Ok(()),
        }
    }
}
