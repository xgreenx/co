//! `clean`, `next` and `hook-listen`, and `MsgWatch`: the arguments of `msg watch`, which `cmd::msg` carries, and the
//! watcher they run.

use clap::Subcommand;
use co_core::Refusal;
use co_github::GitHub;
use co_messages::queue::QueueCheck;
use co_store::task::{Carries, NoCarry};
use co_watch::hook::{Listener, PORT, Secret};
use co_watch::next::{Next, Reads};
use std::io::Write;
use std::process::ExitCode;

use crate::cmd::msg::Print;
use crate::{Checked, Command, Company, Context};

/// The file the owner writes the App's webhook secret to, in the watcher's folder: mode 600, 64 hex characters.
const WEBHOOK_SECRET: &str = "github-webhook-secret";

/// `clean`, `next` and `hook-listen`.
#[derive(Debug, Subcommand)]
pub enum WatchArgs {
    /// What waits on you: your moves on open tasks, the asks you owe an answer, and the PRs of your moves whose CI
    /// failed at their head.
    Next,
    /// Listen on 127.0.0.1:18795, behind a tunnel at /github, for the GitHub App's webhook deliveries, and
    /// hand each signed one to the co daemon.
    HookListen,
}

impl Command for WatchArgs {
    fn queue(&self) -> QueueCheck {
        match self {
            // A read, and a server launchd starts, which waits on no one's queue.
            WatchArgs::Next | WatchArgs::HookListen => QueueCheck::Read,
        }
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        match self {
            WatchArgs::Next => next(&ctx.company, &mut *ctx.out),
            WatchArgs::HookListen => hook_listen(&ctx.company),
        }
    }
}

/// Reads the secret, binds the port and serves until accepting fails. It runs as a launchd agent, which restarts it.
fn hook_listen(company: &Company<'_>) -> Result<ExitCode, Refusal> {
    let secret = Secret::read(&company.home()?.watcher().join(WEBHOOK_SECRET))
        .map_err(|e| Refusal::new(format!("co hook-listen: {e}")))?;
    let daemon = company.socket()?.clone();
    let stopped = Listener::new(secret, daemon).listen();
    Err(Refusal::new(format!("co hook-listen: 127.0.0.1:{PORT}: {stopped}")))
}

/// Prints what waits on the caller, read from the store as committed and from GitHub, which a `COMPANY_TASKS` folder's
/// PRs are not on.
fn next(company: &Company<'_>, out: &mut dyn Write) -> Result<ExitCode, Refusal> {
    let github = company.pr_states()?;
    let mut carry: Box<dyn Carries + '_> = match &github {
        Some(github) => company.carry(github)?,
        None => Box::new(NoCarry),
    };
    let config = company.config()?;
    let reads = Reads {
        store: company.reader()?,
        build: company.build(),
        merge: &config.approvals.merge,
        github: github.as_ref().map(|github| github as &dyn GitHub),
    };
    let next = Next::of(&company.session()?.id, &reads, &mut *carry, company.queue()?)
        .map_err(|error| Refusal::new(format!("co next: {error}")))?;
    out.print(next)?;
    Ok(ExitCode::SUCCESS)
}
