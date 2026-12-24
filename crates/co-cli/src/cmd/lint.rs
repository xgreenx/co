//! `co lint`: places in a repository's Rust source where a type would keep a caller from a mistake or hold a function.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;
use std::{fmt, fs};

use clap::Args;
use co_core::{Command as Process, CommandRunner as _, Done, Env, GitDir, Refusal, RunError, System};
use co_lint::{Place, Repository, RustFile};
use co_messages::queue::QueueCheck;

use crate::{Checked, Command, Context};

/// How long git may take to show one file of a commit.
const DEADLINE: Duration = Duration::from_secs(30);

/// `co lint`.
#[derive(Debug, Args)]
pub struct LintArgs {
    /// The folder or the file to tell of; the types are learned from the whole checkout it lies in.
    #[arg(default_value = ".")]
    path: PathBuf,
    /// Tell only what this commit did not have.
    #[arg(long, value_name = "COMMIT")]
    since: Option<String>,
}

/// One place, as it is told.
struct Told<'p> {
    path: &'p Path,
    place: Place,
}

impl fmt::Display for Told<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}:{}: {}", self.path.display(), self.place.line, self.place)
    }
}

/// A commit of the checkout at `checkout`.
struct Before<'c> {
    checkout: &'c Path,
    commit: &'c str,
}

impl<'c> Before<'c> {
    /// The commit named `commit`, refused when the checkout has none of that name.
    fn at(checkout: &'c Path, commit: &'c str) -> Result<Before<'c>, RunError> {
        let before = Before { checkout, commit };
        before
            .git(&[
                "rev-parse",
                "--quiet",
                "--verify",
                "--end-of-options",
                &format!("{commit}^{{commit}}"),
            ])?
            .checked()?;
        Ok(before)
    }

    fn git(&self, args: &[&str]) -> Result<Done, RunError> {
        let argv = ["git"].iter().chain(args).map(|arg| (*arg).to_owned());
        let command = Process::new(argv, DEADLINE)
            .cwd(self.checkout)
            .env(Env::current().real().for_repo());
        System::default().run(&command)
    }

    /// The file at `path` as the commit has it; none when it has none.
    fn source(&self, path: &Path) -> Result<Option<RustFile>, RunError> {
        let shown = self.git(&["show", &format!("{}:{}", self.commit, path.display())])?;
        Ok(shown
            .succeeded()
            .then(|| RustFile::of(path.to_path_buf(), &String::from_utf8_lossy(&shown.stdout)))
            .flatten())
    }
}

impl LintArgs {
    /// Writes each place to `out`.
    pub fn tell(&self, out: &mut dyn Write) -> Result<ExitCode, Refusal> {
        out.write_all(self.told()?.as_bytes())
            .map_err(|error| Refusal::new(format!("co lint: {error}")))?;
        Ok(ExitCode::SUCCESS)
    }

    fn told(&self) -> Result<String, Refusal> {
        let unread = |error| Refusal::new(format!("co lint: {}: {error}", self.path.display()));
        let path = fs::canonicalize(&self.path).map_err(unread)?;
        let checkout = GitDir::of(&path).map_or_else(|| path.clone(), |git| git.checkout().to_path_buf());
        let sources = RustFile::under(&checkout).map_err(unread)?;
        let repository = Repository::of(&sources);
        let before = match &self.since {
            Some(commit) => Some(Before::at(&checkout, commit).map_err(Refusal::of)?),
            None => None,
        };
        let mut text = String::new();
        for source in &sources {
            let mut places = repository.places(source);
            if places.is_empty() || !checkout.join(&source.path).starts_with(&path) {
                continue;
            }
            if let Some(before) = &before {
                let old = before.source(&source.path).map_err(Refusal::of)?;
                let old = old.map(|old| repository.places(&old)).unwrap_or_default();
                places.retain(|place| !old.iter().any(|old| old.same(place)));
            }
            for place in places {
                text += &Told {
                    path: &source.path,
                    place,
                }
                .to_string();
            }
        }
        Ok(text)
    }
}

impl Command for LintArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        self.tell(ctx.out)
    }
}
