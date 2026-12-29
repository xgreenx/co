//! `co pr pass`: files that the lints can't read, let pass.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    ChangeName,
    Refusal,
};
use co_messages::queue::QueueCheck;
use co_review::lints_pass::LintsPass;

use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::msg::Print,
};

/// Let files pass that the lints can't read for a fault of the tool (team lead), so that the PR or change goes on before the
/// mend. It holds for these files at each later push too, on a request from outside at this commit alone; but not for what a
/// lint finds there, nor once the change itself keeps a lint from reading them.
#[derive(Debug, Args)]
pub struct PassArgs {
    /// The PR's link, or a change's number, `C-0001`.
    change: ChangeName,
    /// A file as its unread ones name it; once for each.
    #[arg(long = "file", value_name = "FILE", required = true)]
    files: Vec<String>,
    /// Why they can't wait for the mend: the task's log keeps it.
    #[arg(long)]
    because: String,
}

impl Command for PassArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    /// Its pull request; one for a change waits on each unread message.
    fn about(&self) -> Option<About> {
        self.change.pull_request().map(|pr| About::requests([pr]))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let PassArgs {
            change,
            files,
            because,
        } = self;
        let place = &ctx.company;
        let mut co = place.judging(place.store(&checked)?)?;
        let (unread, sha) = place.unread_by_tool(&change, co.store.as_ref())?;
        let pass = LintsPass {
            change,
            sha,
            files,
            because,
        };
        let passed = co.pass_lints(&pass, &unread)?;
        for (file, lints) in &passed.0 {
            let lints: Vec<&str> = lints.iter().map(String::as_str).collect();
            ctx.out.print(format_args!(
                "{} waits no longer for {file} by {}\n",
                pass.change,
                lints.join(", ")
            ))?;
        }
        Ok(ExitCode::SUCCESS)
    }
}
