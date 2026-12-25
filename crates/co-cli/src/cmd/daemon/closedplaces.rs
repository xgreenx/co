//! The list of the places that the settings close at any depth: a walk makes it anew each hour, and once the settings
//! change.

use std::path::PathBuf;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use co_core::{Home, Refusal};
use co_sys::ThisThread;
use co_watch::duty::{Duty, Tell};
use jiff::Timestamp;

use crate::cmd::hook::closed::{Closed, SETTINGS};

/// How long after a walk began the next one does.
const EVERY: Duration = Duration::from_secs(60 * 60);

/// The duty that keeps the list.
pub struct ClosedPlaces {
    /// The company's checkout, whose settings name the closed paths.
    pub main: PathBuf,
    /// The home that their paths are under.
    pub home: Home,
    /// The daemon's folder, which the list lies in.
    pub state: PathBuf,
    /// The walk that goes on. It has a thread of its own: a daemon that stops waits for its duties, and a walk takes a
    /// minute.
    pub walk: Option<JoinHandle<Result<(), Refusal>>>,
}

impl ClosedPlaces {
    /// Walks, and puts the list in place whole.
    fn list(main: PathBuf, home: &Home, state: PathBuf) -> Result<(), Refusal> {
        if let Err(error) = ThisThread::background() {
            tracing::warn!(%error, "the walk for the closed places goes at the daemon's own priority");
        }
        let began = Timestamp::now();
        let places = Closed::of(&main, home.path())?.places(began)?;
        places.save(&state)?;
        tracing::info!(took = %Timestamp::now().duration_since(began), "the closed places are listed");
        Ok(())
    }
}

impl Duty for ClosedPlaces {
    const NAME: &'static str = "closed places";
    type Told = ();
    type Error = Refusal;

    fn every(&self, _: Timestamp) -> Duration {
        EVERY
    }

    fn follows(&self) -> Vec<PathBuf> {
        vec![self.main.join(SETTINGS)]
    }

    /// Starts the next walk, and says how the last one failed.
    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, Refusal> {
        let last = match self.walk.take() {
            Some(walk) => walk
                .join()
                .unwrap_or_else(|_| Err(Refusal::new("the walk for the closed places panicked"))),
            None => Ok(()),
        };
        let (main, home, state) = (self.main.clone(), self.home.clone(), self.state.clone());
        let walk = thread::Builder::new()
            .name("co closed places".to_owned())
            .spawn(move || ClosedPlaces::list(main, &home, state))
            .map_err(|e| Refusal::new(format!("the walk for the closed places: {e}")))?;
        self.walk = Some(walk);
        last.map(|()| Vec::new())
    }
}
