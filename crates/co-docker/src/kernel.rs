//! The kernel of the machine, and since when it has been the same: nothing renews it by itself.

use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

/// How long a kernel may stay the same before it counts as old.
const OLD: SignedDuration = SignedDuration::from_hours(45 * 24);

/// The machine's kernel, as Docker has named it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KernelSeen {
    /// Its release, such as `6.8.0-163-generic`.
    release: String,
    /// When Docker first named this one.
    since: Timestamp,
    /// Whether the team lead has been told that it is old.
    #[serde(default)]
    told: bool,
}

impl KernelSeen {
    /// The kernel once Docker names `release` at `now`: `before` where it is the same one.
    pub fn after(
        before: Option<KernelSeen>,
        release: String,
        now: Timestamp,
    ) -> KernelSeen {
        before
            .filter(|seen| seen.release == release)
            .unwrap_or(KernelSeen {
                release,
                since: now,
                told: false,
            })
    }

    /// That it is old, in one line; none until it is.
    pub fn old(&self, now: Timestamp) -> Option<String> {
        let age = now.duration_since(self.since);
        (age > OLD).then(|| {
            format!(
                "The kernel of Docker's machine is old: {} for {} days, since {}. Nothing renews it by itself.",
                self.release,
                age.as_hours() / 24,
                self.since.strftime("%Y-%m-%d")
            )
        })
    }

    /// The same line for the team lead, until [`KernelSeen::told`].
    pub fn untold(&self, now: Timestamp) -> Option<String> {
        self.old(now).filter(|_| !self.told)
    }

    /// The team lead has heard that it is old.
    pub fn told(&mut self) {
        self.told = true;
    }
}
