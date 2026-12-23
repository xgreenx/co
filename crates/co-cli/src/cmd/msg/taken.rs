//! `co msg taken`: a member has a message and says no more to it.

use std::process::ExitCode;

use clap::Args;
use co_core::Refusal;
use co_core::daemon::ask;
use co_messages::envelope::MessageId;
use co_messages::msg::taken::TakenRoute;
use co_messages::queue::QueueCheck;

use super::{ANSWER, Mail, Print as _};

/// `co msg taken`.
#[derive(Debug, Args)]
pub struct Take {
    /// The message to you, `M-…`.
    pub item: MessageId,
}

impl Take {
    /// How it meets the caller's queue.
    pub fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    /// Runs it, to the exit code it ends with.
    pub fn run(self, mail: &mut Mail<'_>) -> Result<ExitCode, Refusal> {
        let from = ask::<TakenRoute>(mail.daemon, &self.item, ANSWER)?;
        mail.out
            .print(format!("taken {}; {from} finds it in co next\n", self.item))?;
        Ok(ExitCode::SUCCESS)
    }
}
