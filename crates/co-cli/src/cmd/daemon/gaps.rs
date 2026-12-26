//! What the lock of macOS closes and leaves open all the same: a file with a second name, or a link that leads out of a
//! closed place. The manager and a team lead hear once how many are new.

use std::{
    collections::BTreeSet,
    io,
    path::PathBuf,
    time::Duration,
};

use co_command::lock::{
    LockFolder,
    Turned,
};
use co_core::{
    Build,
    Home,
    Refusal,
};
use co_watch::duty::{
    Duty,
    Tell,
};
use jiff::Timestamp;
use sha2::{
    Digest as _,
    Sha256,
};

use crate::cmd::{
    hook::{
        closed::Places,
        shelltoml::ShellToml,
    },
    lock::Ways,
};

/// How long after a look the next one is.
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// The duty: a look through all closed places at the daemon's start, once a day, and at once after the lock was laid or
/// switched.
pub struct LockGaps {
    /// The `build` folder of the company's checkout.
    pub build: PathBuf,
    /// The home that the places and the lock's files are in.
    pub home: Home,
    /// The daemon's folder, which the list of the walk for names at any depth lies in.
    pub state: PathBuf,
    /// When the last look was, and how the lock stood then.
    pub looked: Option<(Timestamp, Turned)>,
}

impl Duty for LockGaps {
    const NAME: &'static str = "lock-gaps";
    const EVERY: Duration = EVERY;

    /// The sum of each one's words that was told of, for as long as it stands.
    type Told = BTreeSet<String>;
    type Error = Refusal;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.looked.map(|(at, _)| at + EVERY)
    }

    fn follows(&self) -> Vec<PathBuf> {
        let folder = LockFolder::of(&self.home).map(|folder| folder.path().to_owned());
        folder.into_iter().collect()
    }

    fn pass(
        &mut self,
        told: &mut BTreeSet<String>,
        now: Timestamp,
    ) -> Result<Vec<Tell>, Refusal> {
        let Some(lock) = ShellToml::of(&Build::at(self.build.clone()))
            .map_err(Refusal::of)?
            .lock
        else {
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
        let gaps = lock
            .gaps(folder.home(), &Places::walked(&self.state))
            .map_err(unread)?;
        self.looked = Some((now, turned));
        let gaps: BTreeSet<String> = gaps
            .iter()
            .map(|gap| hex::encode(Sha256::digest(gap.to_string())))
            .collect();
        let ways = Ways {
            count: gaps.difference(told).count(),
            new: true,
        };
        *told = gaps;
        if ways.count == 0 {
            return Ok(Vec::new());
        }
        let text = format!("{ways}: `co lock check` prints them");
        Ok(Tell::leads(&text).into())
    }
}
