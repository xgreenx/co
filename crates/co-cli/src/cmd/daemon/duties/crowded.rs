use co_core::Refusal;
use co_watch::crowded::Crowded;

use super::Starting;

impl Starting<'_> {
    /// Starts [`Crowded`].
    pub(crate) fn crowded(&mut self) -> Result<(), Refusal> {
        self.start(Crowded(self.common.crowd.clone()))
    }
}
