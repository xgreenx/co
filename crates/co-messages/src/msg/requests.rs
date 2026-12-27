//! What the buttons and the open presses go by between two reads of GitHub: the pull requests that the daemon keeps.

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    PullRequestRef,
    Refusal,
    Whole as _,
};
use co_github::Act;
use jiff::Timestamp;

use crate::button::fixed::Look;

/// Since when a pull request stands as it does, and when GitHub last told the older part of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stood {
    /// When GitHub first told it as it is.
    pub since: Timestamp,
    /// When the older part of it was read last.
    pub read: Timestamp,
}

/// The pull requests that the daemon keeps, those of the owner's list and of the open presses among them.
pub trait KeptRequests: Send + Sync {
    /// How `pr` stood when GitHub last told; none where it has not told all yet.
    fn stood(&self, pr: &PullRequestRef) -> Option<Stood>;

    /// `act`, one on a pull request, as the owner reads it before a press, by what is kept of that; none where it does
    /// not tell yet.
    fn look(&self, act: &Act) -> Result<Option<Look>, Refusal>;

    /// Has GitHub asked for `pr` once more soon.
    fn ask(&self, pr: &PullRequestRef);

    /// How many times what is kept changed. Each time wakes the room.
    fn moves(&self) -> u64;
}

/// How the pull request of each open press stood when GitHub was last asked what became of the press.
#[derive(Clone, Debug, Default)]
pub struct Asked(Arc<Mutex<BTreeMap<u32, Stood>>>);

impl Asked {
    /// Whether nothing moved since GitHub was asked of the press on item `n`, whose pull request `stood` so now.
    pub(crate) fn covers(&self, n: u32, stood: Option<Stood>) -> bool {
        stood.is_some() && self.0.lock().whole().get(&n) == stood.as_ref()
    }

    /// GitHub is asked now of the press on item `n`, whose pull request `stood` so before.
    pub(crate) fn note(&self, n: u32, stood: Option<Stood>) {
        let mut asked = self.0.lock().whole();
        match stood {
            Some(stood) => asked.insert(n, stood),
            None => asked.remove(&n),
        };
    }

    /// Forgets the presses that are not among `open`.
    pub(crate) fn keep(&self, open: impl Fn(u32) -> bool) {
        self.0.lock().whole().retain(|n, _| open(*n));
    }
}
