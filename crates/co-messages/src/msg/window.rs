//! A member's quiet window: its unread lines that prompt are due together, once the first one's window
//! ends or a line that rushes arrives, so a burst of lines is one delivery. `msg.prompt`, `msg.wait` and the ringer
//! read the one rule.

use std::time::Duration;

use co_core::At;

use crate::messages::record::Sent;

/// The quiet window over a member's unread lines.
pub struct Window<R> {
    /// The member's window.
    pub quiet: Duration,
    /// Whether a line ends the window at once.
    pub rushes: R,
}

impl<R: Fn(&Sent) -> bool> Window<R> {
    /// When `sent` makes its member's lines due: at once for a line that rushes, else when its window ends.
    pub fn ripe(&self, sent: &Sent) -> At {
        let wait = if (self.rushes)(sent) {
            Duration::ZERO
        } else {
            self.quiet
        };
        sent.at + wait
    }

    /// When the lines of `lines` that prompt are due, none prompting none: the first one's window end, or sooner a
    /// line that rushes.
    pub fn due<'s>(&self, lines: impl IntoIterator<Item = &'s Sent>) -> Option<At> {
        lines
            .into_iter()
            .filter(|sent| sent.prompts())
            .map(|sent| self.ripe(sent))
            .min()
    }
}
