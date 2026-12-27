//! `co msg move`: an ask of the caller's that its reader has not begun goes to a free member of the same role.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    Refusal,
    daemon::ask,
};
use co_messages::{
    envelope::MessageId,
    msg::moved::MoveRoute,
    queue::QueueCheck,
};

use super::{
    ANSWER,
    Mail,
    Print as _,
};

/// `co msg move`.
#[derive(Debug, Args)]
pub struct MoveOn {
    /// Your ask, `M-…`, that its reader has not begun.
    pub item: MessageId,
}

impl MoveOn {
    /// How it meets the caller's queue.
    pub fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    /// Runs it, to the exit code it ends with.
    pub fn run(self, mail: &mut Mail<'_>) -> Result<ExitCode, Refusal> {
        let to = ask::<MoveRoute>(mail.daemon, &self.item, ANSWER)?;
        mail.out.print(format!(
            "{} moved to {to}, whose answer comes to you\n",
            self.item
        ))?;
        Ok(ExitCode::SUCCESS)
    }
}
