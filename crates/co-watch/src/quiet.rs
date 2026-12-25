//! The slow build duty: keeps the file that slows this machine's builds as the staff log says, so the owner's press
//! stands until it is taken back there, and slows them by itself while the machine is busy.

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use co_core::{IfThere as _, TEAM_LEAD};
use co_messages::messages::record::Wake;
use co_run::Busy;
use co_store::roster::{FOLDER, Roster, RosterError};
use co_store::store::{CURRENT, ReadStore};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use thiserror::Error;

use crate::duty::{Duty, Tell};
use crate::load::{Load, Program};

/// How long after a pass the next one looks, where no change of the log or the file brings it sooner.
const EVERY: Duration = Duration::from_secs(60);
/// The first word of a file that the load brought; the second is when.
const BUSY: &str = "busy";
/// A lead hears at most once in this time that the load slowed the builds.
const TOLD: Duration = Duration::from_secs(60 * 60);
/// How many of the programs that use the most a lead hears of.
const MOST: usize = 5;

/// The slow build duty over the file `file`.
pub struct SlowBuilds<L> {
    /// The store whose staff log says how the builds go.
    pub store: Arc<ReadStore>,
    /// The file that slows the builds while it stands.
    pub file: PathBuf,
    /// When the machine is too busy for full speed; never without it.
    pub busy: Option<Busy>,
    /// How busy it is.
    pub load: L,
}

/// What the duty keeps of the load between passes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spell {
    /// Since when the load is above what makes the machine busy.
    pub high: Option<Timestamp>,
    /// Since when it is below what ends that.
    pub low: Option<Timestamp>,
    /// Whether the builds were slowed for this spell, which only a rest ends: who brings full speed back before that is
    /// not overruled.
    pub answered: bool,
    /// When a lead last heard of it.
    pub told: Option<Timestamp>,
}

impl Spell {
    /// Takes in that the load is `load` at `now`.
    fn reads(&mut self, load: f64, busy: &Busy, now: Timestamp) {
        let since = |held: bool, before: Option<Timestamp>| held.then(|| before.unwrap_or(now));
        self.high = since(load > f64::from(busy.above), self.high);
        self.low = since(load < f64::from(busy.below), self.low);
    }

    /// Whether what began at `since` has lasted for `long` at `now`.
    fn lasted(since: Option<Timestamp>, long: Duration, now: Timestamp) -> bool {
        since.is_some_and(|since| Duration::try_from(now.duration_since(since)).is_ok_and(|lasted| lasted >= long))
    }
}

/// Why the file is not as the log says.
#[derive(Debug, Error)]
pub enum SlowBuildsError {
    /// The staff log does not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// The file was not looked at, written or removed.
    #[error("{path}: {source}", path = .path.display())]
    File {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

impl<L: Load> Duty for SlowBuilds<L> {
    const NAME: &'static str = "slow-builds";
    /// None before the first look at the load.
    type Told = Option<Spell>;
    type Error = SlowBuildsError;

    fn every(&self, _: Timestamp) -> Duration {
        EVERY
    }

    fn follows(&self) -> Vec<PathBuf> {
        vec![self.store.root().join(FOLDER).join(CURRENT), self.file.clone()]
    }

    /// Writes the file while the log's last word is slow, and removes one that is no newer than a last word of full speed:
    /// a file somebody writes by hand after that stays theirs. Then it does the same for the load, which never touches a
    /// file it did not bring.
    fn pass(&mut self, told: &mut Option<Spell>, now: Timestamp) -> Result<Vec<Tell>, SlowBuildsError> {
        let last = Roster::of(&*self.store)?.quiet.pop();
        let said_slow = last.as_ref().is_some_and(|last| last.on);
        if let Some(last) = last {
            let kept = match last.on {
                true => self.write(last.at.into()),
                false => self.remove(last.at.into()),
            };
            kept.map_err(self.failed())?;
        }
        // While a person's word slows the builds, the load neither ends that nor adds to it.
        let owns = !said_slow && self.brought().map_err(self.failed())?;
        let Some(busy) = &self.busy else {
            if owns {
                fs::remove_file(&self.file).map_err(self.failed())?;
            }
            *told = None;
            return Ok(Vec::new());
        };
        let load = self.load.load();
        let spell = told.get_or_insert_default();
        spell.reads(load, busy, now);
        if spell.answered {
            if Spell::lasted(spell.low, busy.rest, now) {
                if owns {
                    fs::remove_file(&self.file).map_err(self.failed())?;
                }
                spell.answered = false;
            }
            return Ok(Vec::new());
        }
        if !Spell::lasted(spell.high, busy.after, now) {
            return Ok(Vec::new());
        }
        // One that stands already may be the load's own, of a pass whose message did not go out.
        let brings = owns || self.bring(now).map_err(self.failed())?;
        spell.answered = true;
        if !brings || spell.told.is_some_and(|told| !Spell::lasted(Some(told), TOLD, now)) {
            return Ok(Vec::new());
        }
        spell.told = Some(now);
        Ok(vec![Tell::notice(TEAM_LEAD, self.slowed(load, busy), Wake::Now)])
    }
}

impl<L: Load> SlowBuilds<L> {
    /// What a lead hears once the load slowed the builds.
    fn slowed(&self, load: f64, busy: &Busy) -> String {
        let Busy {
            above,
            after,
            below,
            rest,
        } = busy;
        let programs = match self.load.busiest(MOST) {
            Ok(programs) => programs.iter().map(Program::to_string).collect::<Vec<_>>().join("\n"),
            Err(error) => format!("Which programs use the most is not known: {error}"),
        };
        format!(
            "**This machine builds one thing at a time now, slowly:** its load was above {above} for {after:#}, and is \
             {load:.0}. Full speed comes back by itself once the load was below {below} for {rest:#}. The manager's `co \
             staff quiet off` brings it back at once.\n\nWhat uses the most, in percent of one core:\n{programs}",
            after = SignedDuration::try_from(*after).unwrap_or(SignedDuration::MAX),
            rest = SignedDuration::try_from(*rest).unwrap_or(SignedDuration::MAX),
        )
    }
}

impl<L> SlowBuilds<L> {
    /// The error of a look at the file, or a change of it.
    fn failed(&self) -> impl Fn(io::Error) -> SlowBuildsError + use<L> {
        let path = self.file.clone();
        move |source| SlowBuildsError::File {
            path: path.clone(),
            source,
        }
    }

    /// Writes the file for the load at `now`; whether it did, which it does not where one stands. The file appears with
    /// its text and its time at once.
    fn bring(&self, now: Timestamp) -> io::Result<bool> {
        let second = Timestamp::from_second(now.as_second()).map_err(io::Error::other)?;
        let mut file = NamedTempFile::new_in(self.file.parent().unwrap_or(Path::new(".")))?;
        writeln!(file, "{BUSY} {second}")?;
        file.as_file().set_modified(second.into())?;
        match file.persist_noclobber(&self.file) {
            Ok(_) => Ok(true),
            Err(refused) if refused.error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
            Err(refused) => Err(refused.error),
        }
    }

    /// Whether the load brought the file that stands, and nobody wrote or touched it since: it then has the time its text
    /// names.
    fn brought(&self) -> io::Result<bool> {
        let named = self.named()?;
        Ok(named.is_some() && self.written()? == named)
    }

    /// When the load brought the file, by its text; none for a file of other text, and without one.
    fn named(&self) -> io::Result<Option<Timestamp>> {
        let text = fs::read(&self.file).if_there()?.unwrap_or_default();
        let text = str::from_utf8(&text).unwrap_or_default().trim();
        Ok(text.strip_prefix(BUSY).and_then(|at| at.trim().parse().ok()))
    }

    /// Has the file stand, with the time of the word it follows, `said`: the time of the pass could be later than the next
    /// word, which would then take the file for one written by hand.
    fn write(&self, said: Timestamp) -> io::Result<()> {
        match OpenOptions::new().write(true).create_new(true).open(&self.file) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            made => return made?.set_modified(said.into()),
        }
        match self.written()? {
            Some(written) if written > said => {
                let file = OpenOptions::new().write(true).open(&self.file)?;
                file.set_modified(said.into())
            }
            _ => Ok(()),
        }
    }

    /// Removes the file unless it was written after `since`.
    fn remove(&self, since: Timestamp) -> io::Result<()> {
        match self.written()? {
            Some(written) if written <= since => fs::remove_file(&self.file),
            _ => Ok(()),
        }
    }

    /// When the file was last written; none without one, and for one that holds something but the load's own words, which
    /// the settings could name by mistake.
    fn written(&self) -> io::Result<Option<Timestamp>> {
        let Some(found) = fs::symlink_metadata(&self.file).if_there()? else {
            return Ok(None);
        };
        if !found.is_file() || found.len() > 0 && self.named()?.is_none() {
            return Ok(None);
        }
        let written = found.modified()?;
        written.try_into().map(Some).map_err(io::Error::other)
    }
}
