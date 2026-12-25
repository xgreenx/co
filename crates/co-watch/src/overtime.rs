//! The time of the rows in work: a member whose row has used half of it with no request open, or all of it, is asked once
//! what holds the row up, beside what `co` saw itself.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use co_core::{Build, TaskId};
use co_ledger::gripes::Minutes;
use co_ledger::times::Times;
use co_messages::messages::record::Wake;
use co_messages::messages::room::Room;
use co_run::Runs;
use co_store::order::Subtask;
use co_store::raised::{Stands, TaskQuestions, TellsQuestions as _};
use co_store::roster::Roster;
use co_store::store::ReadStore;
use co_store::task::{Beside, Clock, Task, TaskFile, Tasks as _};
use co_store::{OwnerCell, Row, Waits};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::duty::{Duty, Tell};
use crate::rowtimes::{CountError, RowTurns as _};

/// How often the duty looks: often enough beside the least time that points give.
const PACE: Duration = Duration::from_secs(5 * 60);

/// The duty: a pass over the taken rows of the open tasks.
pub struct Overtime {
    /// The tasks, their plans and the roster.
    pub store: Arc<ReadStore>,
    /// The open questions, for which a row waits.
    pub room: Arc<Room>,
    /// The queue, for how long a row's runs waited.
    pub runs: Runs,
    /// The settings, whose table of times each pass reads.
    pub build: Build,
}

/// How much of its time a row has used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Gone {
    /// Half, with no request open.
    Half,
    /// All.
    All,
}

/// What the duty keeps between passes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OvertimeTold {
    /// The takes in work whose member was asked, by task, moment and rows, each with how much of the time was gone. None before the
    /// first pass, which asks nobody about the time that went before it.
    #[serde(default)]
    asked: Option<BTreeMap<String, Gone>>,
}

/// What one take gave, against its time.
struct Used {
    /// Its rows that are in work, in the plan's order.
    rows: Vec<Subtask>,
    given: Minutes,
    clock: Clock,
    gone: Gone,
}

/// The question to its member.
impl fmt::Display for Used {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Used {
            rows,
            given,
            clock,
            gone,
        } = self;
        let Some(row) = rows.first() else {
            return Ok(());
        };
        let names = rows.iter().map(Subtask::to_string).collect::<Vec<_>>().join(", ");
        let used = Minutes::from(clock.used());
        match gone {
            Gone::Half => write!(
                f,
                "The time of {names} is half over: {used} used of {given}, and no request is open. What holds it up, and is there a \
                 quicker way?"
            )?,
            Gone::All => write!(
                f,
                "The time of {names} is over: {used} used of {given}. What held it up?"
            )?,
        }
        write!(
            f,
            " `co` saw {} in reviews and {} in queues. Name each other blocker: `co gripe \"<one line>\" --lost 20m --row \
             {row}`, so that it is mended for everybody. Leave out no review and no test for the time.",
            Minutes::from(clock.reviews),
            Minutes::from(clock.queue)
        )
    }
}

/// What a pass reads once for all rows.
struct Look {
    roster: Roster,
    waits: Waits,
    questions: TaskQuestions,
}

impl Look {
    /// Whether the unfinished `row` of `task` is in its member's hands: no hold of the owner's, no wait, no question of its member that
    /// nobody has answered, and no merged request that waits to be seen live.
    fn in_hands(&self, task: &Task, row: &Row) -> bool {
        let taker = match row.cell() {
            Some(OwnerCell::Took { by, .. }) => task.names.iter().find(|(_, name)| *name == by),
            _ => None,
        };
        let Some((session, _)) = taker else {
            return false;
        };
        let hold = self.roster.hold.as_ref();
        let held = hold.is_some_and(|hold| hold.holds(&task.id, row.id()));
        let waits = self.waits.wait(&task.id, row).is_some();
        let asks = |stands: &Stands| matches!(stands, Stands::Open { asker, .. } if asker == session);
        let asks = self.questions.asked(&task.id).any(|raised| asks(&raised.stands));
        let merged = task.merged_rows(None).contains_key(row.id()) && !Look::open_request(task, row);
        task.paused.is_none() && !(held || waits || asks || merged)
    }

    /// Whether a request of `row` is open.
    fn open_request(task: &Task, row: &Row) -> bool {
        task.unsettled()
            .any(|pr| task.rows_of(pr).iter().any(|one| one == row.id()))
    }
}

impl Duty for Overtime {
    const NAME: &'static str = "overtime";
    type Told = OvertimeTold;
    type Error = CountError;

    fn every(&self, _: Timestamp) -> Duration {
        PACE
    }

    fn pass(&mut self, told: &mut OvertimeTold, now: Timestamp) -> Result<Vec<Tell>, CountError> {
        let Some(times) = Times::of(&self.build)? else {
            return Ok(Vec::new());
        };
        let all = self.store.tasks()?.tasks;
        let open: Vec<&Arc<Task>> = all.iter().filter(|task| task.open()).collect();
        let ids: Vec<TaskId> = open.iter().filter_map(|task| task.id.parse().ok()).collect();
        let questions = self.room.of(&ids)?;
        let waits = Waits::of(&all, |id| self.store.text(id, TaskFile::Plan), now, &questions)?;
        let look = Look {
            roster: Roster::of(&*self.store)?,
            waits,
            questions,
        };

        let mut asked = BTreeMap::new();
        let mut tells = Vec::new();
        for task in open {
            let Ok(id) = task.id.parse::<TaskId>() else {
                continue;
            };
            let rows = look.waits.rows(&task.id);
            // Rows taken together have one time, and one question.
            let mut takes: BTreeMap<Vec<&str>, Vec<&Row>> = BTreeMap::new();
            for row in rows.iter().filter(|row| row.unfinished()) {
                takes.entry(task.taken_with(row.id())).or_default().push(row);
            }
            for (together, mut own) in takes {
                let taken = together.iter().filter_map(|row| task.row_takes.get(*row));
                let Some(take) = taken.min_by_key(|take| take.at) else {
                    continue;
                };
                // Whoever takes them next has a time of their own.
                let key = format!("{id} {} {}", take.at, together.join(","));
                let last = told.asked.as_ref().and_then(|asked| asked.get(&key)).copied();
                // A mark outlasts a wait of its rows.
                asked.extend(last.map(|gone| (key.clone(), gone)));
                own.retain(|row| look.in_hands(task, row));
                let given = times
                    .given(rows.iter().filter(|one| together.contains(&one.id())))
                    .minutes;
                let whole = SignedDuration::from_mins(i64::from(given.0));
                let since = take.at.into()..now;
                let clock = |row: &Row, turns| {
                    let held = look.roster.held_times(&task.id, row.id());
                    task.clock(row.id(), &since, &Beside { turns, held })
                };
                // The one that waited least tells how long its member could work.
                let clocks = own.iter().map(|row| (*row, clock(row, Vec::new()).used()));
                let Some((longest, used)) = clocks.max_by_key(|(_, used)| *used) else {
                    continue;
                };
                let gone = if given == Minutes::default() {
                    continue;
                } else if used >= whole {
                    Gone::All
                } else if used + used >= whole && !own.iter().any(|row| Look::open_request(task, row)) {
                    Gone::Half
                } else {
                    continue;
                };
                if last.is_some_and(|last| last >= gone) {
                    continue;
                }
                asked.insert(key, gone);
                if told.asked.is_none() {
                    continue;
                }
                let name = |row: &&Row| Subtask {
                    task: id.clone(),
                    row: row.id().to_owned(),
                };
                // It reads the files of the runs, so only for a take to ask about.
                let used = Used {
                    rows: own.iter().map(name).collect(),
                    given,
                    clock: clock(longest, self.runs.turns(task, longest.id())?),
                    gone,
                };
                tells.push(Tell::notice(take.name.clone(), used.to_string(), Wake::Ride));
            }
        }
        told.asked = Some(asked);
        Ok(tells)
    }
}
