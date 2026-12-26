//! `aws`: a short session of an AWS account, from the daemon.

use std::process::ExitCode;

use clap::{Args, Subcommand};
use co_command::aws::{ANSWER, SessionRoute, Wanted};
use co_core::Refusal;
use co_core::daemon::ask;
use co_messages::queue::QueueCheck;

use crate::{Checked, Command, Context};

/// `co aws`.
#[derive(Debug, Args)]
pub struct AwsArgs {
    #[command(subcommand)]
    act: Act,
}

#[derive(Debug, Subcommand)]
enum Act {
    /// Print a session of a profile that `aws.toml` names, as the `credential_process` of a profile in `~/.aws/config`
    /// does: `aws`, and `kubectl` through it, then sign in by themselves.
    Session {
        /// The profile's name in `aws.toml`.
        profile: String,
    },
}

impl Command for AwsArgs {
    /// `aws` starts it at each sign-in and reads what it prints.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let refused = |why: String| Refusal::new(format!("co aws: {why}"));
        let Act::Session { profile } = self.act;
        let session = ask::<SessionRoute>(ctx.company.daemon()?, &Wanted { profile }, ANSWER)
            .map_err(|error| refused(error.to_string()))?;
        let text = serde_json::to_string(&session).map_err(|error| refused(error.to_string()))?;
        writeln!(ctx.out, "{text}").map_err(|error| refused(error.to_string()))?;
        Ok(ExitCode::SUCCESS)
    }
}
