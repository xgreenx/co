//! The listener's count of what anybody can have it refuse: a line a minute, however many requests come.

use std::collections::BTreeMap;
use std::mem;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

/// How long the counts of one line are gathered.
const GATHERED: Duration = Duration::from_secs(60);

/// How often each reason came since the last line, and the signal of the first.
#[derive(Default)]
pub(crate) struct Counts {
    counted: Mutex<Counted>,
    came: Condvar,
}

/// The reasons a line waits to name, and whether the listener ended.
#[derive(Default)]
struct Counted {
    reasons: BTreeMap<&'static str, u64>,
    ended: bool,
}

impl Counts {
    /// Counts one more of `reason`.
    pub(crate) fn add(&self, reason: &'static str) {
        let mut counted = self.counted.lock().unwrap_or_else(PoisonError::into_inner);
        let first = counted.reasons.is_empty();
        *counted.reasons.entry(reason).or_default() += 1;
        if first {
            self.came.notify_all();
        }
    }

    /// Writes one line of the counts for each [`GATHERED`] from the first reason on, none while none comes, until
    /// [`Counts::end`], whose line names the last ones.
    pub(crate) fn write(&self) {
        loop {
            let counted = self.counted.lock().unwrap_or_else(PoisonError::into_inner);
            let counted = self
                .came
                .wait_while(counted, |counted| counted.reasons.is_empty() && !counted.ended)
                .unwrap_or_else(PoisonError::into_inner);
            let (mut counted, _) = self
                .came
                .wait_timeout_while(counted, GATHERED, |counted| !counted.ended)
                .unwrap_or_else(PoisonError::into_inner);
            let reasons = mem::take(&mut counted.reasons);
            let ended = counted.ended;
            drop(counted);
            if !reasons.is_empty() {
                let each: Vec<String> = reasons
                    .iter()
                    .map(|(reason, count)| format!("{count} {reason}"))
                    .collect();
                tracing::warn!(counts = each.join(", "), "co hook-listen: refused requests");
            }
            if ended {
                return;
            }
        }
    }

    /// Ends [`Counts::write`].
    pub(crate) fn end(&self) {
        self.counted.lock().unwrap_or_else(PoisonError::into_inner).ended = true;
        self.came.notify_all();
    }
}
