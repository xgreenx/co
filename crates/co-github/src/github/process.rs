//! A `gh` or `git` run through co-core's runner, its output read as text and its failure named by its command line.

use std::{
    iter,
    path::PathBuf,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    System,
};

use crate::github::{
    error::GitHubError,
    login_file::LoginFile as _,
};

/// How long one `gh` or `git` call may take.
pub(crate) const DEADLINE: Duration = Duration::from_secs(20);

/// git's settings beside [`Command::STEADY`] that name a program which a read or a fetch starts, each at a value that starts
/// none.
const NO_PROGRAM: [(&str, &str); 3] = [
    ("core.askPass", ""),
    // `true` ends well and names no commit.
    ("core.alternateRefsCommand", "true"),
    ("log.showSignature", "false"),
];

/// A program `co` reads through, each call bounded by its deadline.
pub(crate) struct Tool {
    program: PathBuf,
    /// What stands before the words of each call.
    lead: &'static [&'static str],
    pub(crate) env: Env,
    pub(crate) process: System,
    pub(crate) deadline: Duration,
}

impl Tool {
    /// The program at this path, each call bounded by [`DEADLINE`].
    pub(crate) fn new(program: impl Into<PathBuf>) -> Tool {
        Tool {
            program: program.into(),
            lead: &[],
            env: Env::current().real(),
            process: System::default(),
            deadline: DEADLINE,
        }
    }

    /// The gh at this path, which starts where the user's login is closed too.
    pub(crate) fn gh(program: impl Into<PathBuf>) -> Tool {
        let gh = Tool::new(program);
        Tool {
            env: gh.env.past_closed_login(),
            ..gh
        }
    }

    /// git under the settings of the repository it runs in alone ([`Env::own_git`]), but for those that [`Command::STEADY`]
    /// switches off, and none that starts a program, fetches what the repository lacks or puts another object in the place
    /// of one: whoever can write in its folder could else have a program of theirs run here, or a commit read as another.
    pub(crate) fn own_git() -> Tool {
        let git = Tool::new("git");
        let mut env = git.env.own_git();
        let set = |name: String, value: &str| (name.into(), value.to_owned().into());
        for (at, (name, value)) in NO_PROGRAM.iter().enumerate() {
            env.0.extend([
                set(format!("GIT_CONFIG_KEY_{at}"), name),
                set(format!("GIT_CONFIG_VALUE_{at}"), value),
            ]);
        }
        env.0.extend([
            set("GIT_CONFIG_COUNT".to_owned(), &NO_PROGRAM.len().to_string()),
            set("GIT_NO_LAZY_FETCH".to_owned(), "1"),
            set("GIT_NO_REPLACE_OBJECTS".to_owned(), "1"),
        ]);
        Tool {
            lead: &Command::STEADY,
            env,
            ..git
        }
    }

    /// The same, with each call bounded by `deadline` instead.
    pub(crate) fn with_deadline(self, deadline: Duration) -> Tool {
        Tool { deadline, ..self }
    }

    /// `program <args>` on the PATH without the company's shims, which would judge co's own calls again.
    pub(crate) fn command(&self, args: &[&str]) -> Command<'_> {
        let program = self.program.to_string_lossy().into_owned();
        let argv = iter::once(program)
            .chain(self.lead.iter().chain(args).map(|a| (*a).to_owned()));
        Command::new(argv, self.deadline).env(self.env.clone())
    }
}

/// What `gh` ends with where a command needs a login and it holds none.
const SIGNED_OUT: i32 = 4;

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

    /// The failure of `command`, which ended so.
    pub(crate) fn failed(&self, command: String) -> GitHubError {
        if self.code == Some(SIGNED_OUT) {
            return GitHubError::SignedOut { command };
        }
        GitHubError::Failed {
            command,
            stderr: self.stderr.trim().to_owned(),
        }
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
            return Err(done.failed(self.line()));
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
