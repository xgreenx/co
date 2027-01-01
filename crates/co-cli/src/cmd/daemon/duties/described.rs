use std::sync::Arc;

use co_core::{
    Refusal,
    System,
};

use super::Starting;
use crate::cmd::daemon::{
    described::Describes,
    serves::Serves,
};

impl Starting<'_> {
    /// Starts [`Describes`], for the company's daemon alone: each question is paid for.
    pub(crate) fn described(&mut self) -> Result<(), Refusal> {
        if self.common.daemon.serves != Serves::Company {
            return Ok(());
        }
        let nearby = Arc::clone(&self.common.nearby);
        self.start(Describes {
            nearby,
            runner: Arc::new(System::default()),
            left: false,
            encoded: None,
        })
    }
}
