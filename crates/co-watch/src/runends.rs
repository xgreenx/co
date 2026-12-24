//! The run ends duty: tells each member once how its run in the machine's queue ended, so nobody watches the queue.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use co_core::Refusal;
use co_messages::members::KeptStaff;
use co_messages::messages::record::Wake;
use co_messages::messages::room::{Part, Room};
use co_run::{End, Runs, Seen, State};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::duty::{Duty, Tell};

/// How long after a pass the next one looks for a run whose process died, which changes no file.
const EVERY: Duration = Duration::from_secs(300);

/// The run ends duty over the machine's queue.
pub struct RunEnds {
    /// The queue.
    pub runs: Runs,
    /// The staff, whose members are told.
    pub staff: Arc<KeptStaff>,
    /// Told at each pass, which comes when the queue's folder changed.
    pub room: Arc<Room>,
}

/// What the run ends duty keeps between passes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RunEndsTold {
    /// The highest number the last pass saw; none before the first, which tells of no run that is over.
    #[serde(default)]
    pub last: Option<u64>,
    /// The runs that were not over then.
    #[serde(default)]
    pub open: BTreeSet<u64>,
}

impl RunEnds {
    fn output(&self, id: u64) -> String {
        format!("its output: {}", self.runs.log(id).display())
    }

    /// What the owner of a run that is over reads; none where it knows, having ended the run itself.
    fn told(&self, seen: &Seen) -> Option<String> {
        let entry = &seen.entry;
        match &seen.state {
            State::Out { out, .. } if out.by == entry.what.owner => return None,
            State::Ended(End::Released) => return None,
            _ => {}
        }
        let ended = format!("**Run {} {}", entry.id, seen.state);
        let command = entry.what.command.join(" ");
        Some(match command.split_once('\n') {
            _ if command.is_empty() => format!("{ended}.** It was your hold of the queue."),
            // A script stands in the run's file; a message has room for its first line.
            Some((first, _)) => format!("{ended}:** `{first} …`; {}", self.output(entry.id)),
            None => format!("{ended}:** `{command}`; {}", self.output(entry.id)),
        })
    }
}

impl Duty for RunEnds {
    const NAME: &'static str = "run-ends";

    type Told = RunEndsTold;
    type Error = Refusal;

    fn every(&self, _: Timestamp) -> Duration {
        EVERY
    }

    fn follows(&self) -> Vec<PathBuf> {
        vec![self.runs.folder().to_owned()]
    }

    fn pass(&mut self, told: &mut RunEndsTold, _: Timestamp) -> Result<Vec<Tell>, Refusal> {
        self.room.moved(Part::Runs);
        // A run that was over at the last pass is over for good.
        let news = |id| told.open.contains(&id) || told.last.is_none_or(|last| id > last);
        let (open, over): (Vec<_>, Vec<_>) = self.runs.only(news)?.into_iter().partition(|seen| seen.state.open());
        // The first pass tells of nothing: what is over then ended before anybody asked.
        let ended = if told.last.is_some() { over.as_slice() } else { &[] };
        // Whoever is no member has no address.
        let tells = self.staff.read(|_, roster| {
            ended
                .iter()
                .filter(|seen| roster.member(&seen.entry.what.owner).is_some())
                .filter_map(|seen| Some(Tell::notice(&seen.entry.what.owner, self.told(seen)?, Wake::Now)))
                .collect()
        })?;
        told.last = open
            .iter()
            .chain(&over)
            .map(|seen| seen.entry.id)
            .chain(told.last)
            .max()
            .or(Some(0));
        told.open = open.iter().map(|seen| seen.entry.id).collect();
        Ok(tells)
    }
}
