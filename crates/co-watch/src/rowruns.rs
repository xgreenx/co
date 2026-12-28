//! When the runs of each row waited for their turns and went, kept in memory: the folder of runs holds those of a week, and
//! no ask for the time of a row opens it.

use std::{
    collections::BTreeMap,
    io,
    ops::Range,
    sync::{
        Arc,
        Mutex,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Clock,
    Whole as _,
};
use co_messages::messages::{
    mailroom::Mailroom,
    room::{
        Part,
        Room,
    },
};
use co_run::{
    Entry,
    Runs,
    RunsError,
};
use co_store::task::Task;
use jiff::{
    SignedDuration,
    Timestamp,
};

/// How far back the runs are kept.
const KEPT: SignedDuration = SignedDuration::from_hours(8 * 24);
/// How many numbers before the newest one a look asks for again: a run's file may come after that of a later number.
const LATE: u64 = 100;
/// How long the thread waits for news of the queue before it looks again.
const PERIOD: Duration = Duration::from_secs(5 * 60);

/// A run, as the time of its row needs it.
#[derive(Clone, Debug)]
pub(crate) struct Ran {
    owner: String,
    task: Option<String>,
    row: Option<String>,
    added: Timestamp,
    started: Option<Timestamp>,
    ended: Option<Timestamp>,
    /// Whether it waits or goes on. One that died without an end does neither.
    open: bool,
}

/// When the runs of a row waited for their turns, and when they went.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RunTimes {
    pub(crate) turns: Vec<Range<Timestamp>>,
    pub(crate) tests: Vec<Range<Timestamp>>,
}

/// The runs of the last days of this machine's queue.
pub struct RowRuns {
    /// The queue; none where it did not open.
    queue: Option<Runs>,
    /// The runs by their numbers; none before the first look.
    ran: Mutex<Option<BTreeMap<u64, Ran>>>,
}

impl Ran {
    /// The run of `entry`, which is `open` or over.
    pub(crate) fn of(entry: &Entry, open: bool) -> Ran {
        let what = &entry.what;
        // No row waits for one that is a hint.
        let task = what.task.as_ref().filter(|_| what.is_awaited());
        Ran {
            owner: what.owner.clone(),
            task: task.map(ToString::to_string),
            row: what.row.clone(),
            added: entry.added.into(),
            started: entry.started.map(Timestamp::from),
            ended: entry.ended.map(Timestamp::from),
            open,
        }
    }

    /// Whether the member that took `row` of `task` waited for it: it asked for the run, which names no other row. Each row
    /// that the member holds waits for one that names none. To which of them that one belongs, the end of a row says.
    pub(crate) fn waited_for(&self, task: &Task, row: &str) -> bool {
        task.row_takes
            .get(row)
            .is_some_and(|take| take.name == self.owner)
            && self.task.as_deref() == Some(&task.id)
            && self.row.as_deref().is_none_or(|named| named == row)
    }

    /// When it waited for its turn, until `now` where it still does.
    pub(crate) fn turn(&self, now: Timestamp) -> Option<Range<Timestamp>> {
        Some(self.added..self.started.or(self.end(now))?)
    }

    /// When it went, until `now` where it still does.
    fn test(&self, now: Timestamp) -> Option<Range<Timestamp>> {
        Some(self.started?..self.end(now)?)
    }

    fn end(&self, now: Timestamp) -> Option<Timestamp> {
        self.ended.or(self.open.then_some(now))
    }
}

impl RowRuns {
    /// The runs of `queue`, none of which is read yet.
    pub fn of(queue: Option<Runs>) -> RowRuns {
        RowRuns {
            queue,
            ran: Mutex::default(),
        }
    }

    /// Reads what is new in the queue at `now`: the runs that were added, and those that had not ended.
    pub fn renew(&self, now: Timestamp) -> Result<(), RunsError> {
        let Some(queue) = &self.queue else {
            return Ok(());
        };
        let since = now - KEPT;
        if let Some(ran) = &mut *self.ran.lock().whole() {
            return RowRuns::look(queue, ran, since);
        }
        // The first look reads the files of days, and an ask meanwhile waits for none of them.
        let entries = queue.newest()?;
        let late = entries.take_while(|entry| Timestamp::from(entry.added) >= since);
        let late = late.map(|entry| (entry.id, Ran::of(&entry, entry.ended.is_none())));
        let mut ran = late.collect();
        // Whether one without an end still goes on, this tells.
        RowRuns::look(queue, &mut ran, since)?;
        *self.ran.lock().whole() = Some(ran);
        Ok(())
    }

    /// Reads into `ran` the runs of `queue` that it lacks and those that were open, and drops what was over before `since`.
    fn look(
        queue: &Runs,
        ran: &mut BTreeMap<u64, Ran>,
        since: Timestamp,
    ) -> Result<(), RunsError> {
        let open = ran.iter().find(|(_, one)| one.open).map(|(id, _)| *id);
        let newest = ran.keys().next_back().copied().unwrap_or_default();
        let from = newest.saturating_sub(LATE);
        let from = open.map_or(from, |open| open.min(from));
        let asked = |id: u64| ran.get(&id).is_none_or(|one| one.open);
        for seen in queue.only(from, asked)? {
            ran.insert(seen.entry.id, Ran::of(&seen.entry, seen.state.open()));
        }
        ran.retain(|_, one| one.open || one.added >= since);
        Ok(())
    }

    /// Those of the member that took `row` of `task`, since that take and until `now`.
    pub(crate) fn times(&self, task: &Task, row: &str, now: Timestamp) -> RunTimes {
        let Some(take) = task.row_takes.get(row) else {
            return RunTimes::default();
        };
        let since = Timestamp::from(take.at);
        let kept = self.ran.lock().whole();
        let late = kept.iter().flat_map(BTreeMap::values).rev();
        let own: Vec<&Ran> = late
            .take_while(|one| one.added >= since)
            .filter(|one| one.waited_for(task, row))
            .collect();
        RunTimes {
            turns: own.iter().filter_map(|one| one.turn(now)).collect(),
            tests: own.iter().filter_map(|one| one.test(now)).collect(),
        }
    }

    /// Reads from now on, on a thread of its own, what is new in the queue each time that `room` tells of it.
    pub fn follow(
        self: Arc<Self>,
        room: Arc<Room>,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> io::Result<()> {
        let reading = move || {
            loop {
                let seen = room.moves(Part::Runs);
                if let Err(error) = self.renew(clock.now()) {
                    tracing::warn!(%error, "co_watch::rowruns: the times of the runs are as they were");
                }
                let moved = |_: &Mailroom| (room.moves(Part::Runs) != seen).then_some(());
                room.wait(Instant::now() + PERIOD, moved);
            }
        };
        thread::Builder::new()
            .name("co row runs".to_owned())
            .spawn(reading)
            .map(drop)
    }
}
