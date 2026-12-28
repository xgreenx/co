use std::sync::Arc;

use co_core::Refusal;
use co_watch::{
    callersindex::Reviewed,
    lints::Lints,
};

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`Lints`].
    pub(crate) fn lints(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            standings,
            staff,
            merges,
            ..
        } = self.common;
        self.start(Lints {
            github: daemon.github(),
            linter: daemon.linter.clone(),
            reviewed: Arc::clone(standings) as Arc<dyn Reviewed>,
            staff: Arc::clone(staff),
            looks: daemon.head_looks.clone(),
            merges: merges.clone(),
            again: false,
        })
    }
}
