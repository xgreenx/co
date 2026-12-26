//! What the lock of macOS closes and leaves open all the same: a file with a second name, or a link that leads out of a
//! closed place. The manager and a team lead hear of each once, while it stands.

use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use co_command::lock::{LockFolder, Turned};
use co_core::{Build, Home, Refusal};
use co_watch::duty::{Duty, Tell};
use jiff::Timestamp;

use crate::cmd::hook::repaired::ShellToml;

/// How long after a look the next one is.
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// How many one message names.
const NAMED: usize = 20;

/// The duty: a look through all closed places at the daemon's start, once a day, and at once after the lock was laid or
/// switched.
pub struct LockGaps {
    /// The `build` folder of the company's checkout.
    pub build: PathBuf,
    /// The home that the places and the lock's files are in.
    pub home: Home,
    /// When the last look was, and how the lock stood then.
    pub looked: Option<(Timestamp, Turned)>,
}

impl Duty for LockGaps {
    const NAME: &'static str = "lock-gaps";
    const EVERY: Duration = EVERY;

    /// Those told of, each in its own words, for as long as they stand.
    type Told = BTreeSet<String>;
    type Error = Refusal;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.looked.map(|(at, _)| at + EVERY)
    }

    fn follows(&self) -> Vec<PathBuf> {
        let folder = LockFolder::of(&self.home).map(|folder| folder.path().to_owned());
        folder.into_iter().collect()
    }

    fn pass(&mut self, told: &mut BTreeSet<String>, now: Timestamp) -> Result<Vec<Tell>, Refusal> {
        let Some(lock) = ShellToml::of(&Build::at(self.build.clone())).map_err(Refusal::of)?.lock else {
            return Ok(Vec::new());
        };
        // An error of the system names the path, which belongs in no log.
        let unread = |error: io::Error| {
            let why = error.kind();
            Refusal::new(format!(
                "a closed place did not read, `co lock check` says which: {why}"
            ))
        };
        let folder = LockFolder::of(&self.home).map_err(unread)?;
        let turned = folder.turned().map_err(unread)?;
        // The folder holds the list of sessions too, which changes many times a day.
        if self
            .looked
            .is_some_and(|(at, stood)| stood == turned && now < at + EVERY)
        {
            return Ok(Vec::new());
        }
        let gaps = lock.gaps(folder.home()).map_err(unread)?;
        self.looked = Some((now, turned));
        let gaps: BTreeSet<String> = gaps.iter().map(ToString::to_string).collect();
        let fresh: Vec<String> = gaps.difference(told).map(|gap| format!("- {gap}")).collect();
        *told = gaps;
        if fresh.is_empty() {
            return Ok(Vec::new());
        }
        let more = match fresh.len().saturating_sub(NAMED) {
            0 => String::new(),
            more => format!("\n- and {more} more: `co lock check` prints all"),
        };
        let text = format!(
            "**The lock closes these places, and this in them reads all the same.** Take the second name or the link away, \
             close what it leads to, or name it `harmless` in `[lock]` of build/shell.toml.\n\n{}{more}",
            fresh[..fresh.len().min(NAMED)].join("\n")
        );
        Ok(Tell::leads(&text).into())
    }
}
