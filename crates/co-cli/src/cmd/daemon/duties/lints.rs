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
            ..
        } = self.common;
        self.start(Lints {
            github: daemon.github(),
            build: daemon.build.clone(),
            linter: daemon.linter.clone(),
            reviewed: Arc::clone(standings) as Arc<dyn Reviewed>,
            staff: Arc::clone(staff),
            unread: false,
        })
    }
}
