//! What GitHub tells of the open tasks' PRs, read before a pass over them asks for it.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use co_github::{Carry, KeptCarry};

use super::{Task, Tasks as _};
use crate::store::{Store, StoreError};

/// How many PRs one read ahead looks at together.
const AT_ONCE: usize = 8;

/// Reads what a pass over tasks goes on to ask, several PRs at once.
pub trait Ahead {
    /// Reads which earlier verdicts count on each open PR of the open tasks of `store`, unless a read ahead began within
    /// [`co_github::carry::FRESH`]: then the store is not read either. A PR that fails is met again, and told, by the
    /// pass itself.
    fn read_ahead(&self, store: &Store) -> Result<(), StoreError>;
}

impl Ahead for KeptCarry {
    fn read_ahead(&self, store: &Store) -> Result<(), StoreError> {
        self.ahead(|| {
            let listing = store.tasks()?;
            let open = listing.tasks.iter().filter(|task| task.open());
            let prs: Vec<(&Task, &str)> = open
                .flat_map(|task| task.unsettled().map(move |url| (task, url)))
                .collect();
            let urls: Vec<&str> = prs.iter().map(|(_, url)| *url).collect();
            let next = AtomicUsize::new(0);
            let look = |carry: &mut Carry<'_>| {
                carry.expect(&urls);
                while let Some((task, url)) = prs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Err(error) = task.turns(carry).turn(url) {
                        tracing::debug!(%error, url, "co_store::task::ahead: a PR was not read ahead");
                    }
                }
            };
            thread::scope(|scope| {
                for _ in 0..AT_ONCE.min(prs.len()) {
                    scope.spawn(|| self.lend(look));
                }
            });
            Ok(())
        })
        .unwrap_or(Ok(()))
    }
}
