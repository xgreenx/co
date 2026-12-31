//! The company's own programs in `build/checks` of its main checkout: how one is started, and what of its words may be told.

use std::{
    fs,
    io,
    path::PathBuf,
    sync::LazyLock,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    ProgramFile,
    RunError,
    pattern,
};
use regex::Regex;

/// Their folder, from the main checkout's root.
const PROGRAMS: &str = "build/checks";
/// How many bytes of what a program prints are held, and as many of its errors: more than any reader of it takes.
const HELD: u64 = 64 * 1024;
/// The daemon's variables a program gets: whose home, where programs are, and the locale.
const KEPT: [&str; 5] = ["HOME", "PATH", "LANG", "LC_ALL", "LC_CTYPE"];
/// How many characters of a program's own words are told: the last ones, which say why.
const WORDS: usize = 300;
/// What stays out of what is told: an endpoint with its key, an account's number.
static PRIVATE: LazyLock<Regex> = pattern!(r"\w+://\S+|\b\d{12}\b");

/// The programs in [`PROGRAMS`].
pub(crate) struct OwnPrograms {
    /// The main checkout, which each runs in.
    pub(crate) main: PathBuf,
    /// How long each has to end before it is stopped.
    deadline: Duration,
    /// Their environment.
    pub(crate) env: Env,
}

/// Why a program gave no text.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ProgramError {
    /// It is not there.
    #[error("{path}: {source}")]
    Missing {
        /// The program.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// It is a link, a folder or another thing that is no file: a link leads out of the reviewed folder.
    #[error("{} is no plain file", .0.display())]
    NoFile(PathBuf),
    /// It did not start, was stopped at its deadline, or ended with a failure.
    #[error(transparent)]
    Run(#[from] RunError),
}

impl OwnPrograms {
    /// Those in the checkout `main`, each run with [`KEPT`] of `env` for `deadline` at most.
    pub(crate) fn new(main: PathBuf, deadline: Duration, mut env: Env) -> OwnPrograms {
        env.0.retain(|name, _| KEPT.iter().any(|kept| name == kept));
        OwnPrograms {
            main,
            deadline,
            env,
        }
    }

    /// What `program` prints, up to [`HELD`], run by `runner` with `args`. What it started ends with it.
    pub(crate) fn printed(
        &self,
        runner: &impl CommandRunner,
        program: &ProgramFile,
        args: &[String],
    ) -> Result<String, ProgramError> {
        let path = program.within(&self.main.join(PROGRAMS));
        match fs::symlink_metadata(&path) {
            Ok(found) if found.is_file() => {}
            Ok(_) => return Err(ProgramError::NoFile(path)),
            Err(source) => return Err(ProgramError::Missing { path, source }),
        }
        let argv = [path.display().to_string()]
            .into_iter()
            .chain(args.iter().cloned());
        let command = Command::new(argv, self.deadline)
            .cwd(&self.main)
            .env(self.env.clone())
            .guest(HELD);
        let done = runner.run(&command)?.checked()?;
        let printed = String::from_utf8_lossy(&done.stdout);
        Ok(printed.trim().to_owned())
    }
}

/// The end of a failed program's `words`, without what is private in them.
pub(crate) fn why(words: &str) -> String {
    let told = PRIVATE.replace_all(words, "<removed>");
    let skipped = told.chars().count().saturating_sub(WORDS);
    told.chars().skip(skipped).collect()
}
