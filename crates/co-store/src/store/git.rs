//! git as the store runs it, by the switches of [`Command::STEADY`].

use std::{
    fs::File,
    os::fd::AsFd,
    path::Path,
    time::Duration,
};

use co_core::{
    Ancestry,
    Command,
    CommandRunner,
    Done,
    Env,
    RunError,
    Say,
};

use super::snapshot::OWN;

/// How long a git of the store may run.
pub(crate) const DEADLINE: Duration = Duration::from_secs(60);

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
        argv.extend(
            Command::STEADY
                .iter()
                // A path is that path, not a pattern.
                .chain(&["--literal-pathspecs"])
                .chain(args)
                .map(|arg| (*arg).to_owned()),
        );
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

impl Ancestry for Git<'_> {
    fn ran(&self, args: &[&str]) -> Result<Done, RunError> {
        self.ask(&[&[OWN], args].concat())
    }
}
