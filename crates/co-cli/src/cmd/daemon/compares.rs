//! What two commits differ by, for the commands that judge which reviews still count.

use std::sync::Arc;

use co_core::Refusal;
use co_github::{Between, CompareRoute, Copies, ToldCompare};
use co_messages::answer::{Answer, Asking};

/// The daemon's answer to [`CompareRoute`], from the copies that its own judgements read.
pub(crate) struct Compared(pub(crate) Arc<Copies>);

impl Answer<CompareRoute> for Compared {
    fn answer(&self, _: &Asking, between: Between) -> Result<ToldCompare, Refusal> {
        Ok(ToldCompare::by(&self.0, &between))
    }
}
