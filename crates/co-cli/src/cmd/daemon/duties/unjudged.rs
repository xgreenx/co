use std::sync::Arc;

use co_core::{
    Env,
    Refusal,
};
use co_memory::finder::Purse;
use co_watch::{
    unjudged::Unjudged,
    unread::UnreadRows,
};

use super::Starting;
use crate::cmd::{
    daemon::{
        common::Common,
        serves::Serves,
    },
    memory::own::OwnReader,
};

/// The file in the daemon's state folder with what all the readings of a day cost.
const PAID: &str = "note-readings-paid.json";

impl Starting<'_> {
    /// Starts [`Unjudged`] and [`UnreadRows`], for the company's daemon alone: each reading is paid for, out of one purse.
    pub(crate) fn unjudged(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            ..
        } = self.common;
        if daemon.serves != Serves::Company {
            return Ok(());
        }
        let state = daemon.home.state_dir(&daemon.id);
        let reader = Arc::new(OwnReader {
            store: Arc::clone(&daemon.store),
            build: daemon.build.clone(),
            env: Env::current(),
            room: Arc::clone(room),
            purse: Purse::at(state.join(PAID)),
        });
        let unread = UnreadRows {
            store: Arc::clone(daemon.store.reading()),
            staff: Arc::clone(staff),
            settings: daemon.settings.clone(),
            build: daemon.build.clone(),
            room: Arc::clone(room),
            reads: Arc::clone(&reader) as Arc<_>,
            due: None,
        };
        self.start(unread)?;
        let unjudged = Unjudged {
            store: Arc::clone(daemon.store.reading()),
            sends: self.duties.sends.clone(),
            staff: Arc::clone(staff),
            settings: daemon.settings.clone(),
            build: daemon.build.clone(),
            reads: Arc::clone(&reader) as Arc<_>,
            judges: reader,
            due: None,
        };
        self.start(unjudged)
    }
}
