//! `co pr tag`: review groups that a pull request is given by hand.

use std::{
    fmt,
    process::ExitCode,
};

use clap::Args;
use co_core::{
    PullRequestRef,
    Refusal,
};
use co_messages::queue::QueueCheck;
use co_store::task::Task;

use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::msg::Print,
};

/// Add an importance's review groups to a PR, by what it touches (team lead): security for auth, proofs, keys or
/// outside input; design for several modules or a public interface; performance for a hot path or a limit table.
#[derive(Debug, Args)]
pub struct TagArgs {
    /// The PR.
    url: PullRequestRef,
    /// An importance of build/routing.toml.
    importance: String,
    /// Take the tag back: its review groups leave the PR.
    #[arg(long)]
    off: bool,
}

impl Command for TagArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn about(&self) -> Option<About> {
        Some(About::requests([&self.url]))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let TagArgs {
            url,
            importance,
            off,
        } = self;
        let place = &ctx.company;
        let mut co = place.judging(place.store(&checked)?)?;
        let task = match off {
            true => co.untag(&url, &importance)?,
            false => co.tag(&url, &importance)?,
        };
        ctx.out.print(Tagged {
            url: &url,
            task: &task,
        })?;
        Ok(ExitCode::SUCCESS)
    }
}

/// What `co pr tag` prints: the tags the PR carries after the write.
struct Tagged<'t> {
    url: &'t PullRequestRef,
    task: &'t Task,
}

impl fmt::Display for Tagged<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tags = self.task.tags.get(self.url).map(|tags| tags.join(", "));
        writeln!(
            f,
            "{} tagged: {}",
            self.url,
            tags.filter(|t| !t.is_empty()).as_deref().unwrap_or("none")
        )
    }
}
