use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::Arc,
    thread,
};

use co_core::Refusal;
use co_run::{
    Runs,
    What,
};
use co_watch::{
    callersindex::Reviewed,
    recorded::{
        AddError,
        Adds,
        Recordings,
    },
    standings::OpenRequests,
};
use jiff::Timestamp;

use super::Starting;
use crate::cmd::{
    daemon::{
        common::Common,
        copies::CopyUse,
    },
    run::Queue,
};

/// The queue, to which the daemon adds.
pub(crate) struct AddsHere(pub(crate) Runs);

impl Adds for AddsHere {
    fn add(&self, what: What, now: Timestamp) -> Result<u64, AddError> {
        let place = self.0.add(what, now.into())?;
        let run = place.id();
        let mut process = Queue::process(place)?;
        // The daemon lives on: one that is not collected would look alive.
        thread::Builder::new()
            .name("co added run".to_owned())
            .spawn(move || {
                if let Err(error) = process.wait() {
                    tracing::warn!(run, %error, "how the process of an added run ended is not known");
                }
            })?;
        Ok(run)
    }
}

impl Starting<'_> {
    /// Starts [`Recordings`].
    pub(crate) fn recordings(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon, standings, ..
        } = self.common;
        let runs = self.queue()?;
        self.start(Recordings {
            state: daemon.home.state_dir(&daemon.id),
            copies: daemon.mirrors(CopyUse::Callers).folder,
            build: daemon.build.clone(),
            work: Arc::<OpenRequests>::clone(standings) as Arc<dyn Reviewed>,
            runs: runs.clone(),
            adds: Arc::new(AddsHere(runs)),
            is_under_way: false,
            lacking: BTreeSet::new(),
            looks: BTreeMap::new(),
        })
    }
}
