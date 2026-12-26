//! `store.write`: the writes that commands hand in, landed by the daemon.

use std::sync::Arc;

use co_core::Refusal;
use co_messages::{
    answer::Answer,
    envelope::Asking,
};
use co_store::store::{
    By,
    Handed,
    Store,
    WriteRoute,
    Wrote,
};

/// What lands them.
pub struct Written {
    /// The store.
    pub store: Arc<Store>,
}

impl Answer<WriteRoute> for Written {
    fn answer(&self, asking: &Asking, handed: Handed) -> Result<Wrote, Refusal> {
        let by = By {
            member: asking.member.as_str(),
            session: asking.session.as_str(),
        };
        let wrote = self.store.take_in(&handed, by).map_err(Refusal::of)?;
        if let Wrote::Refused(why) = &wrote {
            tracing::warn!(member = %asking.name, %why, "co daemon: a write is refused");
        }
        Ok(wrote)
    }
}
