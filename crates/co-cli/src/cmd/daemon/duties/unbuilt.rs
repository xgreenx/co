use std::sync::Arc;

use co_core::Refusal;
use co_watch::{
    callersindex::Reviewed,
    unbuilt::Unbuilt,
};

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`Unbuilt`].
    pub(crate) fn unbuilt(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            standings,
            staff,
            ..
        } = self.common;
        self.start(Unbuilt {
            state: daemon.home.state_dir(&daemon.id),
            reviewed: Arc::clone(standings) as Arc<dyn Reviewed>,
            staff: Arc::clone(staff),
            looks: daemon.head_looks.clone(),
        })
    }
}
