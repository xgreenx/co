//! The store lock held over the writes that land by one commit.

use std::{
    cell::Cell,
    sync::Arc,
};

use co_core::Whole as _;
use jiff::{
    SignedDuration,
    Timestamp,
};

use super::{
    CURRENT,
    MESSAGES,
    Store,
    StoreError,
    Write,
    settle::Look,
    turn::{
        LOCK,
        Turn,
    },
    write::Laid,
    writing::Writing,
};

/// How long a store goes by what its last write left before a write looks for edits by hand again.
pub(crate) const LOOK: SignedDuration = SignedDuration::from_mins(1);

/// How a write left the store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Left {
    /// The lock's number after it.
    turn: Turn,
    /// The branch's last commit.
    tip: String,
    /// When a write last looked for edits by hand.
    looked: Timestamp,
}

/// The store lock, and the commit that the store stands at.
pub(crate) struct Hold<'s> {
    store: &'s Store,
    writing: Writing<'s>,
    tip: String,
    /// The store is as its last write left it, by what that one kept, and nothing looked for edits by hand.
    pub(crate) known: bool,
    /// When this write, or the last one before it that did, looked for edits by hand.
    looked: Timestamp,
    /// A write did not get onto the disk whole, so the next one settles the store.
    torn: Cell<bool>,
}

impl<'s> Hold<'s> {
    /// Takes the lock of `store`, which is whole then. What is to settle is asked before the lock; where another write was
    /// at work meanwhile, git is asked under it for the files that write changed, and nothing more. A store as its last
    /// write left it is looked at once in [`LOOK`].
    pub(crate) fn take(store: &'s Store) -> Result<Hold<'s>, StoreError> {
        let writing = Writing::enter(store)?;
        store.may_write()?;
        store.start()?;
        if store.git {
            store.own_tree()?;
            store.guard();
            store.committer()?;
        }
        let path = store.root.join(LOCK);
        loop {
            let now = store.now();
            let left = store.left(now)?;
            let look = match (store.git, &left) {
                (false, _) => None,
                (true, Some(_)) => Some(Look::default()),
                (true, None) => store.look()?,
            };
            let (lock, before, turn) =
                Turn::take(&path).map_err(|source| StoreError::Io {
                    path: path.clone(),
                    source,
                })?;
            writing.hold(lock, turn);
            // An odd number, or none, is a write that was cut.
            let whole = before.is_some_and(Turn::is_whole);
            let standing = match look.filter(|_| whole) {
                Some(look) => store.standing(&look)?,
                None => None,
            };
            let known = left.as_ref().is_some_and(|left| {
                before == Some(left.turn) && standing.as_ref() == Some(&left.tip)
            });
            if left.is_some() && !known {
                store.keep(None);
                if whole {
                    // Another program wrote since: what it left is looked at without the lock.
                    writing.release();
                    continue;
                }
            }
            let tip = match standing {
                Some(tip) => tip,
                None if store.git => {
                    store.settle()?;
                    store.tip()?
                }
                None => String::new(),
            };
            let looked = left.filter(|_| known).map_or(now, |left| left.looked);
            return Ok(Hold {
                store,
                writing,
                tip,
                known,
                looked,
                torn: Cell::new(false),
            });
        }
    }

    /// What `decide` makes of a write, once that is on the disk, and what it changed there.
    pub(crate) fn lay<T, E: From<StoreError>>(
        &self,
        decide: impl FnOnce(&mut Write<'_>) -> Result<T, E>,
    ) -> Result<(T, Laid), E> {
        let mut write = Write::new(self.store);
        let decided = decide(&mut write)?;
        let laid = write.lay().inspect_err(|_| self.torn.set(true))?;
        Ok((decided, laid))
    }

    /// Lets the lock go where nothing is to land.
    pub(crate) fn release(self) {
        self.end();
    }

    /// Lets the lock go and keeps how the store stands, where its writes are whole.
    fn end(&self) {
        if self.torn.get() {
            self.store.keep(None);
            return;
        }
        let tip = self.store.left.as_ref().and_then(|_| {
            let tip = self.store.marked();
            tip.inspect_err(
                |error| tracing::debug!(%error, "co-store: the next write looks at the store"),
            )
            .ok()?
        });
        let turn = self.writing.release();
        let left = turn.zip(tip).map(|(turn, tip)| Left {
            turn,
            tip,
            looked: self.looked,
        });
        self.store.keep(left);
    }

    /// Commits `laid`, the writes on the disk, and lets the lock go; the folders they changed go to the journal. An error
    /// takes each of them back, but for [`StoreError::MayStand`].
    pub(crate) fn land(self, laid: Vec<Laid>) -> Result<(), StoreError> {
        let store = self.store;
        let folders = laid.iter().flat_map(|one| one.folders.iter().cloned());
        let folders = folders.collect();
        let tip = match Laid::commit(store, &laid, &self.tip) {
            Ok(tip) => Some(tip),
            // git may fail, or be given up on, after it moved the branch.
            Err(error) => {
                store.keep(None);
                match Laid::stand(store, &laid) {
                    Ok(true) => {
                        tracing::warn!(%error, "git failed after it committed the write, which stands");
                        store.tip().ok()
                    }
                    Ok(false) => {
                        laid.iter().rev().for_each(|one| one.take_back(store));
                        return Err(error);
                    }
                    // Taking the files back could leave HEAD ahead of the disk, so they stay as written, and readers and
                    // the publisher hear of them as of any write.
                    Err(unread) => {
                        store.journal_folders(&folders);
                        drop(self);
                        store.publish_after();
                        return Err(StoreError::MayStand {
                            failed: Arc::new(error),
                            unread: Arc::new(unread),
                        });
                    }
                }
            }
        };
        store.journal_folders(&folders);
        let renamed = match &tip {
            Some(tip) => {
                let log = store.disk(&format!("{MESSAGES}/{CURRENT}"));
                let log = log.unwrap_or_else(|error| {
                    tracing::warn!(%error, "co-store: a later write renames the log");
                    None
                });
                store.rotate(tip, log.as_deref().unwrap_or_default())
            }
            // The next write renames the log.
            None => Vec::new(),
        };
        self.end();
        drop(self);
        let paths = laid.iter().flat_map(Laid::paths);
        store.follow_index(&paths.chain(renamed).collect::<Vec<_>>());
        store.publish_after();
        Ok(())
    }
}

impl Store {
    /// How this store's last write left it, where the lock's number says that nobody wrote since and the last look for
    /// edits by hand is less than [`LOOK`] before `now`.
    fn left(&self, now: Timestamp) -> Result<Option<Left>, StoreError> {
        let Some(kept) = &self.left else {
            return Ok(None);
        };
        let left = kept.lock().whole().clone();
        let turn = Turn::at(&self.root.join(LOCK)).map_err(|e| self.io(LOCK, e))?;
        Ok(left.filter(|left| {
            turn == Some(left.turn) && now.duration_since(left.looked) < LOOK
        }))
    }

    /// Keeps `left` for the next write, where this store keeps that.
    fn keep(&self, left: Option<Left>) {
        if let Some(kept) = &self.left {
            *kept.lock().whole() = left;
        }
    }
}
