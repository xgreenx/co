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
/// What GitHub calls the newest commit of a repository's default branch, whatever the name of that is.
const NEWEST: &str = "HEAD";

/// The files and folders of a repository that rows name, at the commit that their work goes on from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RowCode {
    /// The co that the rows' member runs.
    co: PathBuf,
    repo: Repo,
    /// The head of the rows' open request; none where the default branch is read.
    head: Option<Sha>,
    /// Their paths, each once, a folder before a pattern with a `/` at its end.
    paths: Vec<String>,
}

impl RowCode {
    /// Those that `rows` of `task` name in the first repository of their files cells, since a call reads one, at the head of
    /// the one of their requests `open` there. None where they name no path.
    pub(crate) fn of<'r>(
        (task, rows): (&Task, impl IntoIterator<Item = &'r Row>),
        open: &[OpenRequest],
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
        let head = there.find_map(|one| one.head.clone());
        Some(RowCode {
            co,
            repo,
            head,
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
    /// The command as a shell takes it, and how many paths it leaves out.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let at = self.head.as_ref().map_or(NEWEST, Sha::as_str);
        write!(f, "`{} code --at {}@{at}", quoted(&self.co), self.repo)?;
        for path in self.paths.iter().take(NAMED) {
            write!(f, " {}", quoted(Path::new(path)))?;
        }
        f.write_str("`")?;
        match self.paths.len().saturating_sub(NAMED) {
            0 => Ok(()),
            more => write!(f, ", and {more} more that the row names"),
        }
    }
}
