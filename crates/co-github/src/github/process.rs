//! A `gh` or `git` run through co-core's runner, its output read as text and its failure named by its command line.

use co_core::{Command, CommandRunner};

use crate::github::error::GitHubError;

/// How a command ended: its exit code (None when a signal ended it) and what it printed.
#[derive(Debug)]
pub(crate) struct Done {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

impl Done {
    /// Whether it exited 0.
    pub(crate) fn ok(&self) -> bool {
        self.code == Some(0)
    }
}

/// A command run to its end or its deadline by `process`, whichever comes first.
pub(crate) trait Run {
    /// The command line as typed, for an error.
    fn line(&self) -> String;
    /// How it ended; an error when it cannot start or misses its deadline.
    fn within(&self, process: &dyn CommandRunner) -> Result<Done, GitHubError>;
    /// What it printed; an error too when it exits non-zero.
    fn answer(&self, process: &dyn CommandRunner) -> Result<String, GitHubError> {
        let done = self.within(process)?;
        if !done.ok() {
            return Err(GitHubError::Failed {
                command: self.line(),
                stderr: done.stderr.trim().to_owned(),
            });
        }
        Ok(done.stdout)
    }
}

impl Run for Command<'_> {
    fn line(&self) -> String {
        self.argv().join(" ")
    }

    /// Invalid UTF-8 reads as U+FFFD.
    fn within(&self, process: &dyn CommandRunner) -> Result<Done, GitHubError> {
        let done = process.run(self).map_err(|source| GitHubError::Run {
            command: self.line(),
            source,
        })?;
        Ok(Done {
            code: done.code,
            stdout: String::from_utf8_lossy(&done.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&done.stderr).into_owned(),
        })
    }
}
