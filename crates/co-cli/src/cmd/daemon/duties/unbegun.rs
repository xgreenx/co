use std::sync::Arc;

use co_core::Refusal;
use co_watch::unbegun::{
    Clocks,
    Unbegun,
};

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`Unbegun`].
    pub(crate) fn unbegun(&mut self) -> Result<(), Refusal> {
        let Common { staff, begun, .. } = self.common;
        let unbegun = Unbegun {
            sends: self.duties.sends.clone(),
            begun: begun.clone(),
            staff: Arc::clone(staff),
            attendance: self.present()?,
            clocks: Clocks::default(),
        };
        self.start(unbegun)
    }
}
