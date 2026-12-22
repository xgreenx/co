//! `next`, what waits on the caller, and `hook-listen`, the server for GitHub's webhook deliveries.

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

/// `next` and `hook-listen`.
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
            WatchArgs::Next => ctx.company.print_next(&mut *ctx.out),
            WatchArgs::HookListen => ctx.company.hook_listen(),
        }
    }
}

impl Company<'_> {
    /// Reads the secret, binds the port and serves until accepting fails. It runs as a launchd agent, which restarts
    /// it.
    fn hook_listen(&self) -> Result<ExitCode, Refusal> {
        let secret = Secret::read(&self.home()?.watcher().join(WEBHOOK_SECRET))
            .map_err(|e| Refusal::new(format!("co hook-listen: {e}")))?;
        let daemon = self.socket()?.clone();
        let stopped = Listener::new(secret, daemon).listen();
        Err(Refusal::new(format!("co hook-listen: 127.0.0.1:{PORT}: {stopped}")))
    }

    /// Prints what waits on the caller, read from the store as committed and from GitHub, which a `COMPANY_TASKS`
    /// folder's PRs are not on.
    fn print_next(&self, out: &mut dyn Write) -> Result<ExitCode, Refusal> {
        let github = self.pr_states()?;
        let mut carry: Box<dyn Carries + '_> = match &github {
            Some(github) => self.carry(github)?,
            None => Box::new(NoCarry),
        };
        let config = self.config()?;
        let reads = Reads {
            store: self.reader()?,
            build: self.build(),
            merge: &config.approvals.merge,
            github: github.as_ref().map(|github| github as &dyn GitHub),
        };
        let next = Next::of(&self.session()?.id, &reads, &mut *carry, self.queue()?)
            .map_err(|error| Refusal::new(format!("co next: {error}")))?;
        out.print(next)?;
        Ok(ExitCode::SUCCESS)
    }
}
