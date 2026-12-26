//! What members read of their messages.

use std::sync::Arc;

use co_messages::{
    answer::Served,
    envelope::{
        EndedRoute,
        FindRoute,
        InboxRoute,
        ReadRoute,
        ShowRoute,
    },
    msg::reads::Reading,
    queue::OpenRoute,
};

use super::Handlers;
use crate::cmd::daemon::common::Common;

impl Common<'_> {
    /// The handlers of a member's inbox and of who wrote to whom.
    pub fn mail(&self) -> Handlers {
        let identify = &self.identify;
        let reading = self.reading();
        vec![
            self.carried.clone(),
            Arc::new(Served::<InboxRoute, _>::of(
                reading.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<FindRoute, _>::of(
                reading.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<ShowRoute, _>::of(
                reading.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<ReadRoute, _>::of(
                reading.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<EndedRoute, _>::of(
                reading.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<OpenRoute, _>::of(reading, identify.clone())),
        ]
    }

    /// What reads a member's mail.
    pub fn reading(&self) -> Reading {
        Reading {
            room: self.room.clone(),
            staff: self.staff.clone(),
            owing: self.staff.clone(),
            deliveries: Arc::clone(&self.deliveries),
            clock: self.clock.clone(),
        }
    }
}
