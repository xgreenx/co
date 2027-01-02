//! The harness that runs members' sessions.

use std::path::PathBuf;

use co_core::{
    Home,
    LauncherRecord,
    Presence,
};
use jiff::Timestamp;

/// The launchers' folders, `~/.cache/co-harness/<member name>`, one per member in another harness.
#[derive(Clone, Debug)]
pub struct Launchers(pub PathBuf);

impl Launchers {
    /// The launchers' folders under `home`.
    pub fn of(home: &Home) -> Launchers {
        Launchers(home.launchers())
    }

    /// The member's state as `co staff list` gives it: down unless its launcher runs as the record names it; working
    /// while the CLI it started for a summon runs that turn; idle between summons. A record that does not read is no
    /// launcher, with a warning.
    pub fn state(&self, name: &str) -> Presence {
        let record = LauncherRecord::look(&self.0.join(name));
        match (record.launcher_runs(), record.busy && record.harness_runs()) {
            (true, true) => Presence::Working,
            (true, false) => Presence::Idle,
            (false, _) => Presence::Down,
        }
    }

    /// Whether the usage limit of the member's plan refuses its turns at `now`. False for a member without a launcher.
    pub fn limited(&self, name: &str, now: Timestamp) -> bool {
        let record = LauncherRecord::look(&self.0.join(name));
        record.refused_until.is_some_and(|until| now < until)
    }
}

/// The check that a vendor CLI's local service refuses a call without a token before each turn.
pub mod guard;
/// A harness member's launcher: `co harness run <member>`.
pub mod launcher;
mod tokens;
