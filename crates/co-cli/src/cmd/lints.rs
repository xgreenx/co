//! What the lint says of a pull request: the daemon's answer for a member's, the reviewer's own read for one from
//! outside the company, and the process in which either reads the files.

use std::{
    env,
    io,
    path::Path,
    process::ExitCode,
    sync::Arc,
    time::Duration,
};

use clap::Args;
use co_core::{
    Refusal,
    Sha,
    daemon::ask,
};
use co_github::github::pull_request::PullRequest;
use co_lints::{
    Program,
    Reader,
    Sides,
};
use co_review::diff::Whole;
use co_watch::lints::{
    LintAsk,
    LintRoute,
    Linted,
    Linter,
};

use crate::{
    Checked,
    Command,
    Company,
    Context,
    QueueCheck,
};

/// How long the daemon may take: it may have to fetch the repository first.
const JUDGED: Duration = Duration::from_secs(60);

impl Company<'_> {
    /// What the lint says of `pr`; none where it says nothing, or doesn't read it.
    pub(crate) fn linted(&self, pr: &PullRequest) -> Result<Option<Linted>, Refusal> {
        match LintAsk::of(pr) {
            Some(change) => Ok(ask::<LintRoute>(self.daemon()?, &change, JUDGED)?),
            None => Ok(None),
        }
    }
}

/// The lint over a request by a person outside the company, which the daemon does not parse: its reviewer's command
/// reads it from the reviewer's clone.
pub(crate) trait LintsHere {
    /// The lines for the end of `co pr diff`: each free function that the change adds and that belongs on a type, and
    /// each file that did not read; nothing for a change without Rust. A process of its own parses the files, with a time limit, so a text that ends it
    /// stops nothing; nothing of the change is built or run.
    fn linted_here(&self, clone: &Path) -> String;
}

impl LintsHere for Whole {
    fn linted_here(&self, clone: &Path) -> String {
        // The lint reads Rust alone, so of a request without it it says nothing.
        if !self.paths().any(|path| path.ends_with(".rs")) {
            return String::new();
        }
        let read = (|| {
            let reader = FreeFunctionsArgs::reader()
                .map_err(|e| format!("this binary's path: {e}"))?;
            let (start, head) = self.sides();
            let sha = |text: &str| text.parse::<Sha>().map_err(|e| e.to_string());
            let (start, head) = (sha(start)?, sha(head)?);
            let sides = self.paths().map(|path| (path, path));
            Linter::read(&reader, clone, (&start, &head), sides)
                .map_err(|e| e.to_string())
        })();
        match read.map(|added| added.to_string()) {
            Ok(says) if says.is_empty() => {
                "the lint finds no free function in the Rust this request adds\n"
                    .to_owned()
            }
            Ok(says) => format!(
                "what the lint finds in the Rust this request adds, to post with your review:\n{says}"
            ),
            Err(why) => format!("the lint did not read this request: {why}\n"),
        }
    }
}

/// `co free-functions`: what the daemon and the reviewer's `co pr diff` start to have the files of a change parsed.
#[derive(Debug, Args)]
pub struct FreeFunctionsArgs {}

impl FreeFunctionsArgs {
    /// The command below `co`.
    pub(crate) const NAME: &'static str = "free-functions";

    /// The lint's reader that starts this binary's `co free-functions` for each file it parses.
    pub(crate) fn reader() -> io::Result<Reader> {
        let words = vec![
            env::current_exe()?.display().to_string(),
            Self::NAME.to_owned(),
        ];
        Ok(Reader(Arc::new(Program(words))))
    }
}

impl Command for FreeFunctionsArgs {
    /// It reads its standard input alone, so it never waits on a queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        Sides::answer(io::stdin().lock(), &mut ctx.out)
            .map_err(|e| Refusal::new(format!("co {}: {e}", FreeFunctionsArgs::NAME)))?;
        Ok(ExitCode::SUCCESS)
    }
}
