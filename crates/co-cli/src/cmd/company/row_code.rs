//! The command that prints the code a row begins on, in its member's own clone.

use std::{
    borrow::Cow,
    fmt,
    path::{
        Component,
        Path,
        PathBuf,
    },
};

use co_core::{
    GitDir,
    Home,
    Repo,
};
use co_store::{
    Row,
    task::Task,
};

/// The files and folders of a member's clone that its rows name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RowCode {
    /// The co that its member runs.
    co: PathBuf,
    /// The clone.
    clone: PathBuf,
    /// Their paths there, each once, as the rows name them.
    paths: Vec<String>,
}

impl RowCode {
    /// Those that `rows` of `task` name, in the clone that the member `name` keeps below its folder of work under the name of
    /// the repository: the first repository with such a clone that holds one of them, since a call reads one clone. None where
    /// there is no such clone, or where it holds nothing that they name.
    pub(crate) fn of<'r>(
        (task, rows): (&Task, impl IntoIterator<Item = &'r Row>),
        name: &str,
        home: &Home,
    ) -> Option<RowCode> {
        let mut named: Vec<(Repo, Vec<String>)> = Vec::new();
        for row in rows {
            let repos = task.works_in(row);
            for (within, path) in row.paths_in(&repos) {
                let repo = repos
                    .iter()
                    .find(|repo| within.as_deref() == Some(&*repo.name().to_lowercase()));
                let Some(repo) = repo else { continue };
                match named.iter_mut().find(|(one, _)| one == repo) {
                    Some((_, paths)) => paths.push(path),
                    None => named.push((repo.clone(), vec![path])),
                }
            }
        }
        named.into_iter().find_map(|(repo, named)| {
            let git = GitDir::of(&home.work().join(name).join(repo.name()))?;
            let clone = git.checkout();
            if git.github_origin().as_ref() != Some(&repo) {
                return None;
            }
            let mut paths: Vec<String> = Vec::new();
            for path in named.iter().filter_map(|path| Self::there(path, clone)) {
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
            (!paths.is_empty()).then(|| RowCode {
                co: home.co(),
                clone: clone.to_owned(),
                paths,
            })
        })
    }

    /// The path `named` in `clone`, where that holds it; of a pattern that ends a path, such as `src/**`, the folder before it.
    fn there(named: &str, clone: &Path) -> Option<String> {
        let (folder, last) = named.rsplit_once('/').unwrap_or(("", named));
        let path = if last.contains('*') { folder } else { named };
        let is_plain = Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
        let is_option = path.starts_with('-');
        (!path.is_empty() && is_plain && !is_option && clone.join(path).exists())
            .then(|| path.to_owned())
    }
}

impl fmt::Display for RowCode {
    /// The line as a shell takes it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let word = |path: &Path| {
            let path = path.to_string_lossy();
            shlex::try_quote(&path).map_or_else(|_| path.to_string(), Cow::into_owned)
        };
        write!(f, "cd {} && {} code", word(&self.clone), word(&self.co))?;
        self.paths
            .iter()
            .try_for_each(|path| write!(f, " {}", word(Path::new(path))))
    }
}
