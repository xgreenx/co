use std::sync::Arc;

use co_core::Refusal;
use co_watch::firstlooks::FirstLooks;

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    serves::Serves,
};

impl Starting<'_> {
    /// Starts [`FirstLooks`]; not in a rehearsal, where nobody asks for a judgement.
    pub(crate) fn first_looks(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            merge_looks,
            staff,
            ..
        } = self.common;
        if matches!(daemon.serves, Serves::Rehearsal(_)) {
            return Ok(());
        }
        self.start(FirstLooks {
            looks: merge_looks.clone(),
            staff: Arc::clone(staff),
            settings: daemon.settings.clone(),
        })
    }
}
