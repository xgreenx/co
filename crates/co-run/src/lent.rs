//! A repository of `co`'s own that borrows a clone's objects.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use co_core::{Command, CommandRunner, Done, Env, RunError};
use tempfile::TempDir;

/// An empty bare repository that borrows the objects of a clone. Git reads none of the clone's settings, attributes and
/// hooks there, so no program that they name starts, and it needs no sandbox: macOS allows none inside another.
pub struct LentRepo<'a> {
    runner: &'a dyn CommandRunner,
    deadline: Duration,
    /// The repository.
    own: TempDir,
    /// What git reads of the clone: by the variables that name it.
    lent: Vec<(OsString, OsString)>,
}

/// Why there is none.
#[derive(Debug, thiserror::Error)]
pub enum LentError {
    /// Its folder is not made.
    #[error("no folder for an empty repository: {0}")]
    Folder(#[from] io::Error),
    /// Git does not make it.
    #[error(transparent)]
    Git(#[from] RunError),
}

impl<'a> LentRepo<'a> {
    /// The one that borrows from the folder `objects`; git has `deadline` for each question.
    pub fn of(objects: &Path, runner: &'a dyn CommandRunner, deadline: Duration) -> Result<LentRepo<'a>, LentError> {
        let repo = LentRepo {
            runner,
            deadline,
            own: tempfile::tempdir()?,
            lent: vec![("GIT_ALTERNATE_OBJECT_DIRECTORIES".into(), objects.into())],
        };
        repo.git(&["init", "--quiet", "--bare", "--template=", "."])?
            .checked()?;
        Ok(repo)
    }

    /// It lists the files of the clone's index `index` too, which git only reads.
    pub fn with_index(mut self, index: PathBuf) -> LentRepo<'a> {
        self.lent.push(("GIT_INDEX_FILE".into(), index.into()));
        self
    }

    /// What git answers to `words`. It takes no variable of the caller's that git reads, fetches nothing and takes no
    /// replacement of an object.
    pub fn git(&self, words: &[&str]) -> Result<Done, RunError> {
        let mut env = Env::current().real().own_git();
        env.0.extend(self.lent.iter().cloned());
        env.0.insert("GIT_DIR".into(), self.own.path().into());
        for name in ["GIT_NO_LAZY_FETCH", "GIT_NO_REPLACE_OBJECTS"] {
            env.0.insert(name.into(), "1".into());
        }
        env.0.insert("GIT_OPTIONAL_LOCKS".into(), "0".into());
        let settings = ["-c", "core.hooksPath=/dev/null", "-c", "protocol.allow=never"];
        let command = Command::git(settings.iter().chain(words), self.deadline);
        self.runner.run(&command.cwd(self.own.path()).env(env))
    }
}
