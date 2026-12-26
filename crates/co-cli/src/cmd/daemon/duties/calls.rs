use std::{
    hash::{
        BuildHasher as _,
        Hasher as _,
        RandomState,
    },
    sync::Arc,
};

use co_core::{
    PullRequestRef,
    Refusal,
};
use co_review::answers::AuthorsSides;
use co_store::store::ReadStore;
use co_watch::{
    calls::{
        self,
        Calls,
        KnowsSides,
    },
    duty::Records,
    recalls::Pushes,
};

use super::Starting;
use crate::cmd::daemon::common::Common;

/// The other sides of the bonds of a request, by its author's answers.
struct Bonded(Arc<ReadStore>);

impl KnowsSides for Bonded {
    fn sides(&self, task: &str, pr: &PullRequestRef) -> Vec<String> {
        let sides = AuthorsSides::of(&*self.0, task, pr).unwrap_or_else(|error| {
            tracing::warn!(%error, %pr, "co daemon: what a request does one thing with did not read");
            AuthorsSides::default()
        });
        sides.0.iter().map(ToString::to_string).collect()
    }
}

impl Starting<'_> {
    /// Starts [`Calls`], where the settings have reviewers called.
    pub(crate) fn calls(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            staff,
            calls,
            board,
            ..
        } = self.common;
        let calls = Calls {
            staff: Arc::clone(staff),
            store: Arc::clone(daemon.store.reading()),
            sends: self.duties.sends.clone(),
            github: daemon.github(),
            carry: Arc::clone(&daemon.carry),
            settings: daemon.settings.clone(),
            attendance: self.present()?,
            news: calls.clone(),
            board: board.clone(),
            pushes: Pushes(
                Records::of(&daemon.home, &daemon.id)
                    .folder
                    .join(Pushes::FILE),
            ),
            sides: Arc::new(Bonded(Arc::clone(daemon.store.reading()))),
            sizes: Arc::new(daemon.machine(staff)),
            // The standard library seeds its hashers by chance.
            seed: RandomState::new().build_hasher().finish(),
            looked: calls::Looked::default(),
        };
        self.start(calls)?;
        Ok(())
    }
}
