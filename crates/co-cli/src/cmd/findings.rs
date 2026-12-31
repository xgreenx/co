//! `co findings known`: what the reviews of merged requests left, printed for whoever runs it.

use std::process::ExitCode;

use clap::{
    Args,
    Subcommand,
};
use co_core::{
    MANAGER,
    Refusal,
    Repo,
    TEAM_LEAD,
};
use co_messages::queue::QueueCheck;
use co_review::known::Asked;
use jiff::civil::Date;

use crate::{
    Checked,
    Command,
    Context,
    cmd::msg::Print as _,
};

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
    /// Write those that wait into rows now, in place of when enough of them wait or the oldest merge is a day old. A team lead
    /// or the manager does it.
    #[arg(long, conflicts_with_all = ["since", "weeks"])]
    row: bool,
}

impl Command for FindingsArgs {
    /// It writes with `--row` alone.
    fn queue(&self) -> QueueCheck {
        let FindingsCommand::Known(known) = &self.command;
        match known.row {
            true => QueueCheck::Forward,
            false => QueueCheck::Read,
        }
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let FindingsCommand::Known(known) = self.command;
        let asked = Asked {
            repo: known.repo.as_ref(),
            since: known.since,
        };
        let company = &ctx.company;
        let store = company.store(&checked)?;
        let told = if known.row {
            let what = "to have findings written into a row at once belongs";
            company.seated(store, &[MANAGER, TEAM_LEAD], what)?;
            let rows = company.acting(store)?.leave_all_for_later(asked.repo)?;
            match rows.is_empty() {
                true => "nothing waits for a row\n".to_owned(),
                false => format!("written: {}\n", rows.join(", ")),
            }
        } else if known.weeks {
            company.acting(store)?.reviewed_by_weeks(asked)?.to_string()
        } else {
            company.acting(store)?.known_issues(asked)?.to_string()
        };
        ctx.out.print(told)?;
        Ok(ExitCode::SUCCESS)
    }
}
