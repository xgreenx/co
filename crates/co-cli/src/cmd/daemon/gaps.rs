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
    daemon::closedplaces::Walked,
    hook::shelltoml::ShellToml,
    lock::Ways,
};

/// How long after a look the next one is.
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// The same where no walk looked for a place at any depth: the walk at a daemon's start takes a minute.
const SOON: Duration = Duration::from_secs(10 * 60);

/// The duty: a look through all closed places at the daemon's start, once a day, and at once after the lock was laid or
/// switched.
pub struct LockGaps {
    /// The `build` folder of the company's checkout.
    pub build: PathBuf,
    /// The home that the places and the lock's files are in.
    pub home: Home,
    /// The daemon's folder, which the list of the walk for names at any depth lies in.
    pub state: PathBuf,
    /// Until when the last look serves, and how the lock stood then.
    pub looked: Option<(Timestamp, Turned)>,
}

impl Duty for LockGaps {
    const NAME: &'static str = "lock-gaps";
    const EVERY: Duration = EVERY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;

    /// The sum of each one's words that was told of, for as long as it stands.
    type Told = BTreeSet<String>;
    type Error = Refusal;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.looked.map(|(until, _)| until)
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
                "a closed place did not read, `co lock check --paths` says which: {why}"
            ))
        };
        let folder = LockFolder::of(&self.home).map_err(unread)?;
        let turned = folder.turned().map_err(unread)?;
        // The folder holds the list of sessions too, which changes many times a day.
        if self
            .looked
            .is_some_and(|(until, stood)| stood == turned && now < until)
        {
            return Ok(Vec::new());
        }
        let walked = Walked::of(&lock, folder.home(), Some(&self.state), now);
        let gaps = lock.gaps(folder.home(), &walked.paths).map_err(unread)?;
        // Without a walk for each place, what was told of before may stand still, and the next look comes soon.
        let whole = walked.unsought == 0;
        self.looked = Some((now + if whole { EVERY } else { SOON }, turned));
        let gaps: BTreeSet<String> = gaps
            .iter()
            .map(|gap| hex::encode(Sha256::digest(gap.to_string())))
            .collect();
        let ways = Ways {
            count: gaps.difference(told).count(),
            new: true,
        };
        match whole {
            true => *told = gaps,
            false => told.extend(gaps),
        }
        if ways.count == 0 {
            return Ok(Vec::new());
        }
        let text = format!("{ways}: `co lock check --paths` names them");
        Ok(Tell::leads(&text).into())
    }
}
