//! Whether a notice reaches a member: some session of it can take the notice, running now or resumed by a wake.

use std::{
    error::Error,
    path::PathBuf,
    sync::Arc,
};

use co_core::CompanySession;

use crate::ring::{
    Processes,
    RingState,
};

/// Which members a session can take a notice for.
pub trait Reach: Send + Sync {
    /// Whether the member running a session can be reached, as one look at the machine finds it.
    fn look(&self) -> Box<dyn Fn(&str) -> bool + '_>;
}

/// The members of Claude Code, by its session records and the conversations the ringer keeps.
pub struct Wakeable {
    /// The machine the members run on.
    pub processes: Arc<dyn Processes>,
    /// The ringer's state file.
    pub ringer: PathBuf,
}

impl Reach for Wakeable {
    /// A member is reached while a process runs its session, or while the conversation the ringer would resume has its
    /// folder, as [`Ringer::tick`](crate::ring::Ringer::tick) finds it. Everybody counts as reached while the ringer's
    /// state or the session records do not read.
    fn look(&self) -> Box<dyn Fn(&str) -> bool + '_> {
        let unread = |error: &dyn Error| {
            tracing::warn!(%error, "co watch.github: who can be woken was not read");
            Box::new(|_: &str| true)
        };
        let state = match RingState::read(&self.ringer) {
            Ok(state) => state,
            Err(error) => return unread(&error),
        };
        let records = match self.processes.records() {
            Ok(records) => records,
            Err(error) => return unread(&error),
        };
        Box::new(move |member| {
            let session = member.parse::<CompanySession>().ok();
            let resumed = session.and_then(|session| state.resumed.get(&session));
            let (mine, _) =
                records.of(member, resumed.map(ToString::to_string).as_deref(), None);
            mine.iter().any(|record| self.processes.alive(record))
                || resumed.is_some_and(|conversation| {
                    self.processes.folder(conversation).is_some()
                })
        })
    }
}
