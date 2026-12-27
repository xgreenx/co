//! What a reviewer wrote on a draft, as the daemon keeps it for that reviewer.

use co_core::Refusal;
use co_messages::answer::{
    Answer,
    Asking,
};
use co_review::early::{
    Early,
    EarlyAsk,
    EarlyRoute,
    EarlyWords,
};

/// The words in the daemon's folder.
pub struct KeptEarly(pub EarlyWords);

impl Answer<EarlyRoute> for KeptEarly {
    fn answer(&self, asking: &Asking, ask: EarlyAsk) -> Result<Option<Early>, Refusal> {
        Ok(self.0.does(asking.member.as_str(), &ask)?)
    }
}
