//! git as the store runs it: the repository's own settings, hooks and attributes decide nothing, and a path is a path.

use std::{
    fs::File,
    os::fd::AsFd,
    path::Path,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    RunError,
    Say,
};

/// How long a git of the store may run.
pub(crate) const DEADLINE: Duration = Duration::from_secs(60);

/// What every git of the store runs with.
const SETTINGS: [&str; 18] = [
    // The repository's own settings by which git takes a changed file for an unchanged one.
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.trustctime=true",
    "-c",
    "core.checkStat=default",
    // What is committed is the file's own bytes, whatever attributes or line ends are set: the empty tree has none.
    "--attr-source=4b825dc642cb6eb9a060e54bf8d69288fbee4904",
    "-c",
    "core.attributesFile=/dev/null",
    "-c",
    "core.autocrlf=false",
    // The clone's hooks would edit a write after its check, or wait for the lock it holds.
    "-c",
    "core.hooksPath=/dev/null",
    // A signature asks a person for their key, and the write would hold the store until they answer.
    "-c",
    "commit.gpgsign=false",
    // A path is that path, not a pattern.
    "--literal-pathspecs",
    // Upkeep is the publisher's: one that git starts by itself runs on in the background with the store lock.
    "-c",
    "maintenance.auto=false",
];

/// git as the store runs it in one folder.
pub(crate) struct Git<'a> {
    process: &'a dyn CommandRunner,
    cwd: &'a Path,
    held: Option<File>,
    env: Option<Env>,
    deadline: Duration,
}

impl<'a> Git<'a> {
    /// git run by `process` in `cwd`.
    pub(crate) fn new(process: &'a dyn CommandRunner, cwd: &'a Path) -> Git<'a> {
        Git {
            process,
            cwd,
            held: None,
            env: None,
            deadline: DEADLINE,
        }
    }

    /// Each git run for `deadline` at most.
    pub(crate) fn within(self, deadline: Duration) -> Git<'a> {
        Git { deadline, ..self }
    }

    /// Each git holding the store lock `held`, so the lock outlives a writer killed while that git runs.
    pub(crate) fn holding(self, held: Option<File>) -> Git<'a> {
        Git { held, ..self }
    }

    /// Each git run with `env` alone, in place of this process's environment for a repository.
    pub(crate) fn with_env(self, env: Env) -> Git<'a> {
        Git {
            env: Some(env),
            ..self
        }
    }

    /// git's standard output for `args`; an error when it does not exit 0. `paths` go to its standard input.
    pub(crate) fn run(
        &self,
        args: &[&str],
        paths: Option<&[String]>,
    ) -> Result<String, RunError> {
        let done = self.process.run(&self.command(args, paths))?.checked()?;
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }

    /// git's standard output for `args`, byte for byte, with `input` on its standard input; an error when it does not
    /// exit 0.
    pub(crate) fn bytes(
        &self,
        args: &[&str],
        input: Vec<u8>,
    ) -> Result<Vec<u8>, RunError> {
        let command = self.command(args, None).input(input);
        Ok(self.process.run(&command)?.checked()?.stdout)
    }

    /// git for `args`, however it ended.
    pub(crate) fn ask(&self, args: &[&str]) -> Result<Done, RunError> {
        self.process.run(&self.command(args, None))
    }

    /// git for `args` in a talk, however it ended: `next` tells what is said to it by all it answered so far.
    pub(crate) fn talk(
        &self,
        args: &[&str],
        next: impl Fn(&[u8]) -> Say + Send + Sync + 'static,
    ) -> Result<Done, RunError> {
        self.process.run(&self.command(args, None).talk(next))
    }

    /// The command for `args`, with `paths` on its standard input and the lock it holds.
    fn command(&self, args: &[&str], paths: Option<&[String]>) -> Command<'_> {
        let mut argv = vec![
            "git".to_owned(),
            "-C".to_owned(),
            self.cwd.display().to_string(),
        ];
        argv.extend(SETTINGS.iter().chain(args).map(|arg| (*arg).to_owned()));
        let command = match paths {
            Some(paths) => {
                argv.extend([
                    "--pathspec-from-file=-".to_owned(),
                    "--pathspec-file-nul".to_owned(),
                ]);
                Command::new(argv, self.deadline).input(paths.join("\0"))
            }
            None => Command::new(argv, self.deadline),
        };
        let env = self
            .env
            .clone()
            .unwrap_or_else(|| Env::current().real().for_repo());
        let command = command.env(env);
        match &self.held {
            None => command,
            Some(lock) => command.hold(lock.as_fd()),
        }
    }
}
