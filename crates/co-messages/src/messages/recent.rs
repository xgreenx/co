//! The messages of the last [`RESENT`], which a send looks back on for the one it repeats.

use super::{
    RESENT,
    record::Sent,
};

/// The messages logged since the last one older than [`RESENT`] before the last message, in order.
#[derive(Debug, Default)]
pub(crate) struct Recent(Vec<Sent>);

impl Recent {
    /// Keeps `sent` and lets go of those a look back from it on can no longer reach: every one up to the last that is
    /// older than [`RESENT`] before it, since a look back stops at the first message older than its window.
    pub(crate) fn add(&mut self, sent: Sent) {
        let since = sent.at - RESENT;
        self.0.push(sent);
        if let Some(older) = self.0.iter().rposition(|m| m.at < since) {
            self.0.drain(..=older);
        }
    }

    /// The message `draft` repeats, as [`Sent::repeats`] finds it. A draft dated before the last message logged looks
    /// back no further than that one's window.
    pub(crate) fn repeated(&self, draft: &Sent) -> Option<&Sent> {
        draft.repeats(&self.0)
    }
}
