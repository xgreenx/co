//! `co findings known`: what the reviews of merged requests left, printed for whoever runs it.

use std::{
    process::ExitCode,
    time::Duration,
};

use clap::{
    Args,
    Subcommand,
};
use co_core::{
    Refusal,
    Repo,
    daemon::ask,
};
use co_messages::queue::QueueCheck;
use co_review::{
    known::Asked,
    leftover::FindingsRowRoute,
};
use jiff::civil::Date;

use crate::{
    Checked,
    Command,
    Context,
    cmd::msg::Print as _,
};

/// How long `--row` waits: past the daemon's reads of GitHub, one repository and one reviewed commit after another.
const ANSWER: Duration = Duration::from_secs(120);

/// `co findings`.
#[derive(Debug, Args)]
pub struct FindingsArgs {
    #[command(subcommand)]
    command: FindingsCommand,
}

#[derive(Debug, Subcommand)]
enum FindingsCommand {
    /// The known issues, which their reviewers leave as they are, and what they left for later that no row holds yet: each with
    /// its place at the reviewed commit, its request and who found it
    Known(KnownArgs),
}

/// `co findings known`.
#[derive(Debug, Args)]
struct KnownArgs {
    /// Of this repository alone, as `owner/name`.
    repo: Option<Repo>,
    /// Of the requests that merged on this day or later, as `2026-12-31`.
    #[arg(long, value_name = "day")]
    since: Option<Date>,
    /// By weeks: how many findings were to be mended at once, later or not at all, how many of them are mended, how often a
    /// request was sent back, and what each round of a review found and took.
    #[arg(long)]
    weeks: bool,
    /// Write those that wait into rows now, one for each repository, in place of when the oldest one waited a day. A team lead
    /// or the manager does it.
    #[arg(long, conflicts_with_all = ["since", "weeks"])]
    row: bool,
}

impl Command for FindingsArgs {
    /// The daemon writes, with `--row` alone.
    fn queue(&self) -> QueueCheck {
        let FindingsCommand::Known(known) = &self.command;
        match known.row {
            true => QueueCheck::Forward,
            false => QueueCheck::Read,
        }
    }

    fn run(self, ctx: &mut Context<'_>, _: Checked<Self>) -> Result<ExitCode, Refusal> {
        let FindingsCommand::Known(known) = self.command;
        let asked = Asked {
            repo: known.repo.as_ref(),
            since: known.since,
        };
        let company = &ctx.company;
        let told = if known.row {
            let rows = ask::<FindingsRowRoute>(company.daemon()?, &known.repo, ANSWER)?;
            match rows.is_empty() {
                true => "nothing waits for a row\n".to_owned(),
                false => format!("written: {}\n", rows.join(", ")),
            }
        } else if known.weeks {
            company.looking()?.reviewed_by_weeks(asked)?.to_string()
        } else {
            company.looking()?.known_issues(asked)?.to_string()
        };
        ctx.out.print(told)?;
        Ok(ExitCode::SUCCESS)
    }
}
