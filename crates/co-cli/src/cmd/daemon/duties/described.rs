use std::sync::Arc;

use co_core::{
    Refusal,
    System,
};

use super::Starting;
use crate::cmd::daemon::described::Describes;

impl Starting<'_> {
    /// Starts [`Describes`].
    pub(crate) fn described(&mut self) -> Result<(), Refusal> {
        let nearby = Arc::clone(&self.common.nearby);
        self.start(Describes {
            nearby,
            runner: Arc::new(System::default()),
            left: false,
            encoded: None,
        })
    }
}
