//! `co prs`: where each pull request the board draws stands, from the daemon, which keeps them from GitHub's events.

use std::{
    io,
    process::ExitCode,
    time::Duration,
};

use clap::Args;
use co_core::{
    Refusal,
    daemon,
};
use co_messages::queue::QueueCheck;
use co_watch::prs::{
    Ask,
    PrsRoute,
};

use crate::{
    Checked,
    Command as CliCommand,
    Context,
};

/// How long the call waits: past the daemon's first read of every PR, and within the board's 60 s.
const ANSWER: Duration = Duration::from_secs(50);

/// `co prs --json`: reads the PRs' links on standard input as `{"prs": [<link>, …]}` and prints the version-1 document;
/// with `"titles": true` beside them, each PR's title too.
#[derive(Debug, Args)]
pub struct PrsArgs {
    /// Print the document as JSON, its one form.
    #[arg(long, required = true)]
    json: bool,
}

impl CliCommand for PrsArgs {
    /// It reads GitHub and the store and writes neither, so it never waits on a queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let ask: Ask = serde_json::from_reader(io::stdin().lock()).map_err(|e| {
            Refusal::new(format!("co prs: standard input is no PR links: {e}"))
        })?;
        let document = daemon::ask::<PrsRoute>(ctx.company.daemon()?, &ask, ANSWER)?;
        let printed = serde_json::to_string(&document)
            .map_err(|e| Refusal::new(format!("co prs: the document: {e}")))?;
        ctx.out
            .write_all(format!("{printed}\n").as_bytes())
            .map_err(|e| Refusal::new(format!("co prs: {e}")))?;
        Ok(ExitCode::SUCCESS)
    }
}
