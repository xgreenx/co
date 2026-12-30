//! The list of the places that the lock closes at any depth, for the look for second names of them: a walk makes it anew
//! each hour, and once the lock's table changes. The list that a daemon left serves the next one until then. A walk opens the folders that changed since the
//! last one alone.

mod folders;
mod places;

use std::{
    fs,
    path::{
        Path,
        PathBuf,
    },
    thread::{
        self,
        JoinHandle,
    },
    time::Duration,
};

use co_core::{
    Build,
    Home,
    Refusal,
};
use co_github::Part;
use co_sys::ThisThread;
use co_watch::duty::{
    Duty,
    Tell,
};
use jiff::Timestamp;

use crate::cmd::hook::shelltoml::{
    FILE,
    ShellToml,
};

pub use folders::Walk;
pub use places::Places;
pub(crate) use places::Walked;

/// How long after a walk began the next one does.
const EVERY: Duration = Duration::from_secs(60 * 60);

/// The duty that keeps the list.
pub struct ClosedPlaces {
    /// The `build` folder of the company's checkout, whose table names the places.
    pub build: PathBuf,
    /// The home that they are under.
    pub home: Home,
    /// The daemon's folder, which the list lies in.
    pub state: PathBuf,
    /// The walk that goes on. It has a thread of its own: a daemon that stops waits for its duties, and a walk takes a
    /// minute.
    pub walk: Option<JoinHandle<Result<(), Refusal>>>,
}

impl ClosedPlaces {
    /// How long the list in place still serves at `now`; none where the next walk is due.
    fn serves(&self, now: Timestamp) -> Option<Duration> {
        let table = fs::metadata(self.build.join(FILE)).ok()?;
        let age = Places::read(&self.state, now)?.age(&table, now)?;
        EVERY.checked_sub(age).filter(|left| !left.is_zero())
    }

    /// Walks, and puts the list in place whole; once more where the table changed meanwhile.
    fn list(build: &Path, home: &Home, state: &Path) -> Result<(), Refusal> {
        if let Err(error) = ThisThread::background() {
            tracing::warn!(%error, "the walk for the closed places goes at the daemon's own priority");
        }
        let table = || ShellToml::of(&Build::at(build.to_owned())).map_err(Refusal::of);
        loop {
            let (began, read) = (Timestamp::now(), table()?);
            let places = read.lock.as_ref().map_or(&[][..], |lock| &lock.places);
            let mut walk = Walk::of(places, home.path(), state, began)?;
            walk.save(state)?;
            let (folders, opened) = walk.counts();
            tracing::info!(took = %Timestamp::now().duration_since(began), folders, opened, "the closed places are listed");
            if table()? == read {
                return Ok(());
            }
        }
    }
}

impl Duty for ClosedPlaces {
    const NAME: &'static str = "closed places";
    const EVERY: Duration = EVERY;
    /// It tells nobody.
    const WAITS: bool = false;
    type Told = ();
    type Error = Refusal;

    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        Some(now + self.serves(now)?)
    }

    fn follows(&self) -> Vec<PathBuf> {
        vec![ShellToml::followed(&self.build)]
    }

    /// Starts the next walk, unless one goes on still or the list serves, and says how the last one failed.
    fn pass(&mut self, (): &mut (), now: Timestamp) -> Result<Vec<Tell>, Refusal> {
        if self.walk.as_ref().is_some_and(|walk| !walk.is_finished()) {
            return Ok(Vec::new());
        }
        let last = match self.walk.take() {
            Some(walk) => walk.join().unwrap_or_else(|_| {
                Err(Refusal::new("the walk for the closed places panicked"))
            }),
            None => Ok(()),
        };
        if self.serves(now).is_some() {
            return last.map(|()| Vec::new());
        }
        let (build, home, state) =
            (self.build.clone(), self.home.clone(), self.state.clone());
        let walk = thread::Builder::new()
            .name("co closed places".to_owned())
            .spawn(move || {
                Part::here().does(|| ClosedPlaces::list(&build, &home, &state))
            })
            .map_err(|e| Refusal::new(format!("the walk for the closed places: {e}")))?;
        self.walk = Some(walk);
        last.map(|()| Vec::new())
    }
}
