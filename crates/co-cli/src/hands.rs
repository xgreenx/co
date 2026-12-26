//! A command's writes, handed to the daemon of its store.

use std::time::Duration;

use co_core::daemon::{
    Daemon,
    Socket,
    Unanswered,
    ask,
};
use co_store::store::{
    Handed,
    Hands,
    Unhanded,
    WriteRoute,
    Wrote,
};
use serde_json::value::RawValue;

/// How long a write may take to land: many may wait for the store lock before it.
const LANDS: Duration = Duration::from_secs(60);

/// The daemon at a socket, asked once: where none listens, the command writes by itself at once.
pub(crate) struct DaemonHands(pub(crate) Socket);

impl Daemon for DaemonHands {
    fn ask_line(
        &self,
        route: &str,
        ask: &RawValue,
        deadline: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        self.0.ask_line(route, ask, deadline)
    }
}

impl Hands for DaemonHands {
    fn hand(&self, handed: &Handed) -> Result<Wrote, Unhanded> {
        ask::<WriteRoute>(self, handed, LANDS).map_err(|error| match error {
            // A daemon without the route refuses it, as it does a caller that is no member.
            Unanswered::NotRunning | Unanswered::Deadline(_) | Unanswered::Refused(_) => {
                tracing::debug!(%error, "co: the command writes by itself");
                Unhanded::NotTaken
            }
            Unanswered::Lost | Unanswered::Late(_) | Unanswered::Garbled(_) => {
                Unhanded::MayStand(error.to_string())
            }
        })
    }
}
