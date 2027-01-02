//! How the checks of `co check` ended, as each tells it.

use std::sync::Arc;

use co_watch::{
    checkcounts::{
        CheckLog,
        ChecksCounted,
    },
    duty::Records,
};

use super::Handlers;
use crate::cmd::daemon::common::Common;

impl Common<'_> {
    /// The handler that writes them down.
    pub fn checks_counted(&self) -> Handlers {
        let records = Records::of(&self.daemon.home, &self.daemon.id);
        vec![Arc::new(ChecksCounted {
            log: CheckLog::of(&records),
        })]
    }
}
