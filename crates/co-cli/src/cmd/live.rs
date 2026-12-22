//! `co live`: the checks of a live system.

use std::process::ExitCode;

use clap::Subcommand;
use co_check::{LiveToml, SessionBrowser};
use co_core::{Refusal, System};
use co_messages::queue::QueueCheck;
use co_review::company::CompanyError;

use crate::cmd::msg::Print;
use crate::{Checked, Command, Context};

/// The checks, each by what it reads.
#[derive(Debug, Subcommand)]
pub enum LiveArgs {
    /// The browser the end-to-end tests drive: the newest image and the newest due Chrome are served, and
    /// Dependabot still opens base PRs.
    SessionBrowser,
}

impl Command for LiveArgs {
    /// It reads live systems and writes nothing, so it never waits on a queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let live = LiveToml::of(ctx.company.build()).map_err(CompanyError::from)?;
        let report = match self {
            LiveArgs::SessionBrowser => SessionBrowser {
                place: &live.session_browser,
                github: &ctx.company.github()?,
                runner: &System::default(),
            }
            .check(ctx.company.now()),
        };
        ctx.out.print(&report)?;
        Ok(match report.holds() {
            true => ExitCode::SUCCESS,
            false => ExitCode::FAILURE,
        })
    }
}
