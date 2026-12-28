//! `co usage`: the tokens each task used and what for, per UTC day, and each member's live state, from the daemon's
//! tally of its members' logs; and the list prices they are counted at.

use std::{
    io,
    process::ExitCode,
    time::Duration,
};

use clap::{
    ArgGroup,
    Args,
};
use co_core::{
    Refusal,
    daemon,
};
use co_messages::queue::QueueCheck;
use co_usage::{
    Ask,
    Prices,
    UsageRoute,
};
use jiff::civil::Date;

use crate::{
    Checked,
    Command as CliCommand,
    Context,
    cmd::msg::Print,
};

/// How long the call waits for the tally: past a read of the logs that grew since the last answer, and within the
/// board's 60 s.
const ANSWER: Duration = Duration::from_secs(50);

/// `co usage --json`: reads the tasks and staff the board hands it on standard input, `co task list --json`'s object
/// with `co staff list --json`'s list as `staff`, and prints the version-3 document. `co usage --prices` prints each
/// model's list price and reads no log.
#[derive(Debug, Args)]
#[group(skip)]
#[command(group(ArgGroup::new("form").required(true).args(["json", "prices"])))]
pub struct UsageArgs {
    /// Print the document as JSON, its one form.
    #[arg(long)]
    json: bool,
    /// With `--json`: count the tokens from this UTC day on, as `2026-12-15`.
    #[arg(long, requires = "json")]
    since: Option<Date>,
    /// Print each model's list price in USD per million tokens, with its page and the day it was read there.
    #[arg(long)]
    prices: bool,
}

impl CliCommand for UsageArgs {
    /// It reads the tally and writes nothing, so it never waits on a queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        if self.prices {
            ctx.out
                .print(Prices::of(ctx.company.build()).map_err(Refusal::of)?)?;
            return Ok(ExitCode::SUCCESS);
        }
        let mut ask: Ask = serde_json::from_reader(io::stdin().lock()).map_err(|e| {
            Refusal::new(format!(
                "co usage: standard input is no tasks and staff: {e}"
            ))
        })?;
        ask.since = self.since;
        let document = daemon::ask::<UsageRoute>(ctx.company.daemon()?, &ask, ANSWER)?;
        let printed = serde_json::to_string(&document)
            .map_err(|e| Refusal::new(format!("co usage: the document: {e}")))?;
        ctx.out
            .write_all(format!("{printed}\n").as_bytes())
            .map_err(|e| Refusal::new(format!("co usage: {e}")))?;
        Ok(ExitCode::SUCCESS)
    }
}
