//! `co tell`: a member's note to the owner, in the task's talk on the page.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;
use co_core::{Refusal, TaskId};
use co_messages::queue::QueueCheck;

use crate::cmd::msg::{BodyFile, Print as _};

use crate::{Checked, Command, Context};

/// Tell the owner what happened in a task you work on: a step that ended, a result with its numbers, a choice made
/// without them, a changed plan. It stands in the task's talk on their page. It asks nothing: a question is `co ask`.
#[derive(Debug, Args)]
pub struct TellArgs {
    /// The task.
    pub task: TaskId,
    /// The note; - reads standard input.
    #[arg(long)]
    pub body_file: BodyFile,
    /// A picture, a PDF or another file of your own work folder that goes with it; once for each.
    #[arg(long = "file")]
    pub files: Vec<PathBuf>,
}

impl Command for TellArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let text = self.body_file.read()?.trim().to_owned();
        let company = &ctx.company;
        let store = company.store(&checked)?;
        let again = company.acting(store)?.tell_owner(self.task.as_str(), text, || {
            if self.files.is_empty() {
                return Ok(Vec::new());
            }
            let (daemon, outbox) = (company.daemon()?, company.outbox()?);
            let files = outbox.store_all(&self.files, daemon)?;
            outbox.without_secrets(files, &company.config()?.approvals)
        })?;
        let already = match again {
            true => "\nYou wrote here today already: put what belongs together into one note.",
            false => "",
        };
        ctx.out
            .print(format_args!("told the owner in {}{already}\n", self.task))?;
        Ok(ExitCode::SUCCESS)
    }
}
