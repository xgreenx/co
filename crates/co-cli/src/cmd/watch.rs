//! `next`, what waits on the caller, and `webhook`, the server for GitHub's webhook deliveries.

use clap::Subcommand;
use co_core::{Refusal, daemon};
use co_github::NoCarry;
use co_ledger::decisions::Ledger;
use co_messages::queue::QueueCheck;
use co_store::raised::TaskQuestions;
use co_store::roster::Standing;
use co_store::task::KeptFiles;
use co_watch::conflicts::ConflictsTold;
use co_watch::hook::{Deadlines, Listener, PORT, Secret};
use co_watch::next::{Next, NextRoute, Reads};
use std::io::Write;
use std::process::ExitCode;
use std::time::Duration;

use crate::cmd::msg::Print;
use crate::cmd::update::Job;
use crate::{Checked, Command, Company, Context};

/// The file the owner writes the App's webhook secret to, in the watcher's folder: mode 600, 64 hex characters.
const WEBHOOK_SECRET: &str = "github-webhook-secret";

/// How long `co next` waits for the daemon: it folds every task's log and asks GitHub how the caller's PRs stand.
const NEXT: Duration = Duration::from_secs(50);

/// `next` and `webhook`.
#[derive(Debug, Subcommand)]
pub enum WatchArgs {
    /// What waits on you: your moves on open tasks, the asks you owe an answer, and the PRs of your moves whose CI
    /// failed at their head.
    Next,
    /// Listen on 127.0.0.1:18795, behind a tunnel at /github, for the GitHub App's webhook deliveries, and
    /// hand each signed one to the co daemon.
    Webhook,
}

impl Command for WatchArgs {
    fn queue(&self) -> QueueCheck {
        match self {
            // A read, and a server launchd starts, which waits on no one's queue.
            WatchArgs::Next | WatchArgs::Webhook => QueueCheck::Read,
        }
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        match self {
            WatchArgs::Next => ctx.company.print_next(&mut *ctx.out),
            WatchArgs::Webhook => ctx.company.webhook(),
        }
    }
}

impl Company<'_> {
    /// Reads the secret, binds the port and serves until accepting fails. It runs as a launchd agent, which restarts
    /// it.
    fn webhook(&self) -> Result<ExitCode, Refusal> {
        Job::Webhook.begin(self.build());
        let secret = Secret::read(&self.home()?.watcher().join(WEBHOOK_SECRET))
            .map_err(|e| Refusal::new(format!("co webhook: {e}")))?;
        let daemon = self.socket()?.clone();
        let stopped = Listener::new(secret, daemon, Deadlines::default()).listen();
        Err(Refusal::new(format!("co webhook: 127.0.0.1:{PORT}: {stopped}")))
    }

    /// Prints the owner's hold while one stands, then what waits on the caller.
    fn print_next(&self, out: &mut dyn Write) -> Result<ExitCode, Refusal> {
        if let Standing::Held(hold) = Standing::of(&**self.reader()?) {
            out.print(format_args!("{hold}\n"))?;
        }
        out.print(self.next()?)?;
        Ok(ExitCode::SUCCESS)
    }

    /// What waits on the caller: folded here with no carry on a `CO_STORE` folder, whose PRs GitHub does not hold, else
    /// the daemon's.
    fn next(&self) -> Result<Next, Refusal> {
        let refused = |error: String| Refusal::new(format!("co next: {error}"));
        if self.copy_folder().is_none() {
            return daemon::ask::<NextRoute>(self.daemon()?, &(), NEXT).map_err(|error| refused(error.to_string()));
        }
        let ledger = Ledger::of(&**self.reader()?).map_err(|error| refused(error.to_string()))?;
        let reads = Reads {
            ledger: Some(&ledger),
            store: self.reader()?,
            merge: &self.config()?.approvals.merge,
            github: None,
            files: &KeptFiles::default(),
            conflicts: Some(&ConflictsTold::default()),
            holds: &|_| Ok(Vec::new()),
            questions: &|_| Ok(TaskQuestions::default()),
        };
        Next::of(&self.session()?.id, &reads, &mut NoCarry, self.queue()?).map_err(|error| refused(error.to_string()))
    }
}
