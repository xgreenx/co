//! What members read of their messages.

use std::sync::Arc;

use co_messages::{
    answer::Served,
    envelope::{
        EndedRoute,
        FindRoute,
        InboxRoute,
        LentRoute,
        ReadRoute,
        ShowRoute,
    },
    files::Files,
    msg::{
        reads::Reading,
        runs::{
            OwedAtRoute,
            Runs,
            Sitting,
        },
    },
    queue::OpenRoute,
};
use co_store::action::Action;

use super::Handlers;
use crate::cmd::daemon::common::Common;

/// The seats over a copy of a store: known, and none, since no duty calls a reviewer there.
struct NoSeats;

impl Sitting for NoSeats {
    fn open(&self) -> Option<Vec<Action>> {
        Some(Vec::new())
    }
}

impl Common<'_> {
    /// The handlers of a member's inbox.
    pub fn mail(&self) -> Handlers {
        let identify = &self.identify;
        let reading = self.reading();
        vec![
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
            Arc::new(Served::<LentRoute, _>::of(
                reading.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<OpenRoute, _>::of(reading, identify.clone())),
            Arc::new(Served::<OwedAtRoute, _>::of(
                self.runs_told(),
                identify.clone(),
            )),
        ]
    }

    /// What tells the mailroom who runs which action.
    pub fn runs_told(&self) -> Runs {
        let seats: Arc<dyn Sitting> = match self.daemon.is_copy() {
            true => Arc::new(NoSeats),
            false => Arc::new(self.seat_takes()),
        };
        Runs {
            room: Arc::clone(&self.room),
            staff: Arc::clone(&self.staff),
            seats,
            settings: self.daemon.settings.clone(),
            turn: Arc::clone(&self.runs_turn),
        }
    }

    /// The files that words, answers and messages name.
    pub fn files(&self) -> Files {
        Files::beside(&self.daemon.home.words_dir(&self.daemon.id))
    }

    /// What reads a member's mail.
    pub fn reading(&self) -> Reading {
        Reading {
            room: self.room.clone(),
            staff: self.staff.clone(),
            owing: self.staff.clone(),
            deliveries: Arc::clone(&self.deliveries),
            files: self.files(),
            clock: self.clock.clone(),
        }
    }
}
