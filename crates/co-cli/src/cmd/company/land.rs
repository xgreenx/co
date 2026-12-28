//! `co change merge`: the daemon puts a reviewed change into the main branch of a repository on this computer.

use std::{
    fmt,
    process::ExitCode,
    time::Duration,
};

use clap::Args;
use co_core::{
    ChangeId,
    Refusal,
    ShortSha as _,
    daemon::ask,
};
use co_messages::queue::QueueCheck;
use co_review::merge::local::{
    LocalMerge,
    LocalMergeRoute,
};

use crate::{
    Checked,
    Command,
    Context,
    cmd::msg::Print,
};

/// How long the merge may take: it lays the company's settings to check them, and the files of the checkout that stands on
/// the main branch.
const MERGED: Duration = Duration::from_secs(300);

/// Merge a reviewed change into the main branch of its repository on this computer. The daemon merges the very commit
/// that the reviewers approved, once every review is in and each test that `build/approvals.toml` asks for passed there. A
/// main branch that moved on goes into the change first, which is then read again.
#[derive(Debug, Args)]
pub struct LandArgs {
    /// The change's number, `C-0001`.
    change: ChangeId,
}

/// The merge as its asker reads it.
struct Told(LocalMerge);

impl fmt::Display for Told {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let LocalMerge {
            change,
            repo,
            main,
            head,
            runs,
            unasked,
            settings,
            ahead,
        } = &self.0;
        let at = head.short_sha();
        writeln!(f, "{change} is merged: {main} of {repo} holds {at}.")?;
        match runs.as_slice() {
            [] => {
                let why = unasked.as_deref().unwrap_or("its files ask for none");
                writeln!(f, "No test was asked: {why}.")?;
            }
            runs => {
                let runs: Vec<String> = runs.iter().map(u64::to_string).collect();
                writeln!(f, "Passed on its files: run {}.", runs.join(", "))?;
                if let Some(left) = unasked {
                    writeln!(f, "{left}")?;
                }
            }
        }
        if let Some(told) = settings {
            writeln!(f, "{told}")?;
        }
        if let Some(branch) = ahead {
            writeln!(
                f,
                "Branch {branch} stands at another commit, which no reviewer read: it is not in."
            )?;
        }
        Ok(())
    }
}

impl Command for LandArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn run(self, ctx: &mut Context<'_>, _: Checked<Self>) -> Result<ExitCode, Refusal> {
        let daemon = ctx.company.daemon()?;
        let merged = ask::<LocalMergeRoute>(daemon, &self.change, MERGED)?;
        ctx.out.print(Told(merged))?;
        Ok(ExitCode::SUCCESS)
    }
}
