//! `msg.stands`: what keeps the caller from its work, as the line it reads first: the owner's hold of the staff, else a
//! person's stop of the caller. It reads the roster and the transcripts' cuts, never the mailroom.

use std::sync::Arc;

use co_core::{
    CompanySession,
    Refusal,
};
use co_store::store::ReadStore;

use crate::{
    answer::{
        Answer,
        Asking,
    },
    envelope::StandsRoute,
};

/// A person's stop of a member, as co-session's cuts of the transcripts judge it.
pub trait Stops: Send + Sync {
    /// The line a person's stop of `member` that stands now has it read first, its staff named by their names; none
    /// while no stop stands.
    fn line(&self, member: &CompanySession) -> Option<String>;
}

/// `msg.stands`'s answer, over the store's roster and the members' stops.
pub struct Standing {
    /// The store whose roster holds the owner's hold.
    pub store: Arc<ReadStore>,
    /// The members' stops.
    pub stops: Arc<dyn Stops>,
}

impl Answer<StandsRoute> for Standing {
    /// The owner's hold while it stands, whoever asks; else a person's stop of the asking member; else none.
    fn answer(&self, asking: &Asking, (): ()) -> Result<Option<String>, Refusal> {
        let roster = self.store.roster().map_err(|e| {
            Refusal::new(format!("the daemon cannot read the roster: {e}"))
        })?;
        if let Some(hold) = roster.full_hold() {
            return Ok(Some(hold.to_string()));
        }
        Ok(self.stops.line(&asking.member))
    }
}
