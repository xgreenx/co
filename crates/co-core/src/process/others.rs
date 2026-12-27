//! Git over a clone that others write: it reads their files, and nothing that their settings name starts.

use std::{
    path::Path,
    time::Duration,
};

use super::{
    Command,
    CommandRunner,
    Done,
    Env,
    RunError,
};

/// The program that starts another in a sandbox; macOS alone has it.
pub const SANDBOX: &str = "/usr/bin/sandbox-exec";
/// Git alone starts, itself included; it writes nothing and reaches no network.
const PROFILE: &str = r#"(version 1)(allow default)
(deny process-exec*)(allow process-exec* (literal (param "GIT")))
(deny file-write*)(allow file-write* (literal "/dev/null"))
(deny network*)"#;
/// What [`SANDBOX`] ends with where it starts no program, as inside a sandbox of its caller's own. Git never does.
pub const UNSTARTED: i32 = 71;

/// The settings of a clone that name a program, switched off, and its attributes, by which a file names one.
const UNLED: [&str; 7] = [
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "core.attributesFile=/dev/null",
    "--attr-source=4b825dc642cb6eb9a060e54bf8d69288fbee4904",
];

/// A clone whose files and settings others write.
#[derive(Clone, Copy)]
pub struct OthersClone<'a> {
    top: &'a Path,
    runner: &'a dyn CommandRunner,
    deadline: Duration,
}

impl<'a> OthersClone<'a> {
    /// The one whose top folder is `top`. `deadline` is how long git has for each question about it.
    pub fn at(
        top: &'a Path,
        runner: &'a dyn CommandRunner,
        deadline: Duration,
    ) -> OthersClone<'a> {
        OthersClone {
            top,
            runner,
            deadline,
        }
    }

    /// What git answers to `args`, which only read. It asks the clone at this very folder, never one around it, takes
    /// no lock and fetches nothing.
    ///
    /// No program starts but git: one that the clone's settings or attributes name is refused, and git fails where it
    /// cannot do without it. The clone is read in the sandbox or not at all: on Linux, and inside a sandbox of the
    /// caller's own, which allows no second one, the answer is [`RunError::Unread`].
    pub fn git(&self, args: &[&str]) -> Result<Done, RunError> {
        let mut env = Env::current().real().for_repo();
        let around = self.top.parent().unwrap_or(self.top);
        for (name, value) in [
            ("GIT_OPTIONAL_LOCKS", "0".as_ref()),
            ("GIT_NO_LAZY_FETCH", "1".as_ref()),
            ("GIT_TERMINAL_PROMPT", "0".as_ref()),
            ("GIT_CEILING_DIRECTORIES", around.as_os_str()),
        ] {
            env.0.insert(name.into(), value.to_owned());
        }
        let git = env.real_tool("git", self.top);
        // The sandbox knows a program by its path without links.
        let git = git
            .canonicalize()
            .unwrap_or(git)
            .to_string_lossy()
            .into_owned();
        let param = format!("GIT={git}");
        let lead = [SANDBOX, "-D", &param, "-p", PROFILE, &git];
        let argv = [&lead[..], &UNLED, args].concat();
        let command = Command::new(argv.into_iter().map(str::to_owned), self.deadline);
        let unread = |why: String| RunError::Unread {
            clone: self.top.to_path_buf(),
            why,
        };
        let done = match self.runner.run(&command.cwd(self.top).env(env)) {
            Err(error @ RunError::Spawn { .. }) => return Err(unread(error.to_string())),
            done => done?,
        };
        if done.code == Some(UNSTARTED) {
            return Err(unread(done.said()));
        }
        Ok(Done {
            program: "git".to_owned(),
            ..done
        })
    }
}
