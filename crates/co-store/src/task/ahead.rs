//! What GitHub tells of the open tasks' PRs, read before a pass over them asks for it.

use std::{
    sync::atomic::{
        AtomicUsize,
        Ordering,
    },
    thread,
};

use co_core::PullRequestRef;
use co_github::{
    Beside as _,
    Carry,
    KeptCarry,
};

use super::{
    ByThread,
    Task,
    Tasks as _,
};
use crate::store::{
    ReadStore,
    StoreError,
};

/// How many PRs one read ahead looks at together.
const AT_ONCE: usize = 8;

/// Reads what a pass over tasks goes on to ask, several PRs at once.
pub trait Ahead {
    /// Reads which earlier verdicts count on each open PR of the open tasks of `store`, unless a read ahead began within
    /// [`co_github::carry::FRESH`]: then the store is not read either. A PR that fails is met again, and told, by the
    /// pass itself.
    fn read_ahead(&self, store: &ReadStore) -> Result<(), StoreError>;
}

impl Ahead for KeptCarry {
    fn read_ahead(&self, store: &ReadStore) -> Result<(), StoreError> {
        self.ahead(|| {
            let listing = store.tasks()?;
            let open = listing.iter().filter(|task| task.open());
            let prs: Vec<(&Task, &PullRequestRef)> = open
                .flat_map(|task| task.unsettled_prs().map(move |pr| (task, pr)))
                .collect();
            let asked: Vec<&PullRequestRef> = prs.iter().map(|(_, pr)| *pr).collect();
            let next = AtomicUsize::new(0);
            let look = |carry: &mut Carry<'_>| {
                carry.expect(&asked);
                while let Some((task, pr)) = prs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Err(error) = task.turns(carry).by(&ByThread).turn(*pr) {
                        tracing::debug!(%error, %pr, "co_store::task::ahead: a PR was not read ahead");
                    }
                }
            };
            thread::scope(|scope| {
                for _ in 0..AT_ONCE.min(prs.len()) {
                    scope.beside(|| self.lend(look));
                }
            });
            Ok(())
        })
        .unwrap_or(Ok(()))
    }
}
