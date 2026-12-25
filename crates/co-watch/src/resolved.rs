//! The rows that waited and wait no more: each one's owners hear what came, a free one is offered, and a task's lead
//! hears which of its rows ended and which wait for something that never comes.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use co_core::{Body, FileStamp, Finished, MANAGER, Refusal, TaskId};
use co_messages::messages::record::Wake;
use co_messages::messages::room::{Part, Room};
use co_store::roster::{Roster, RosterError};
use co_store::store::{ReadStore, StoreError};
use co_store::task::{Task, TaskFile, Tasks as _};
use co_store::{Need, Row, Stands, Wait, Waits};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::duty::{Duty, News, Tell};

/// How long the duty sleeps where nothing it hears of brings a pass.
const PACE: Duration = Duration::from_secs(60 * 60);
/// How long one wait for a change of the store lasts.
const IDLE: Duration = Duration::from_secs(24 * 60 * 60);

/// Offers a free row to the members who can take it.
pub trait Offering: Send + 'static {
    /// The offers of `row` of `task`; none where no member can take it now.
    fn offers(&self, task: &Task, row: &Row) -> Result<Vec<Tell>, Refusal>;
}

/// The duty: one pass at each change of an open task's plan.
pub struct Resolved<O> {
    /// The tasks, their plans and the roster.
    pub store: Arc<ReadStore>,
    /// Counts the changes of the store.
    pub room: Arc<Room>,
    /// Who hears of a free row.
    pub offers: O,
}

/// What the duty keeps between passes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolvedTold {
    /// The rows of each open task that waited at the last pass, by their ids; none before the first.
    #[serde(default)]
    waiting: Option<BTreeMap<String, BTreeSet<String>>>,
    /// What rows waited for then and never comes.
    #[serde(default)]
    never: BTreeSet<Never>,
    /// How many ends of its rows each task's lead heard of.
    #[serde(default)]
    ended: BTreeMap<String, usize>,
}

/// A row waits for a name that never comes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Never {
    task: String,
    /// The name, as the row gives it.
    name: String,
    /// Why it never comes.
    stands: Stands,
    row: String,
}

/// Why a pass told nothing.
#[derive(Debug, Error)]
pub enum ResolvedError {
    /// The tasks or a plan did not read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The roster did not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// Nobody could tell who takes a free row.
    #[error(transparent)]
    Offers(#[from] Refusal),
}

/// The open tasks and their plans as one pass reads them.
struct Look {
    tasks: Vec<Arc<Task>>,
    roster: Roster,
    waits: Waits,
}

impl Look {
    fn of(store: &ReadStore) -> Result<Look, ResolvedError> {
        let tasks = store.tasks()?.tasks;
        let waits = Waits::of(&tasks, |id| store.text(id, TaskFile::Plan))?;
        Ok(Look {
            roster: Roster::of(store)?,
            tasks,
            waits,
        })
    }

    fn open(&self) -> impl Iterator<Item = &Task> {
        self.tasks.iter().map(|task| &**task).filter(|task| task.open())
    }

    /// The unfinished rows of `task`.
    fn rows(&self, task: &Task) -> impl Iterator<Item = &Row> {
        self.waits.rows(&task.id).iter().filter(|row| row.unfinished())
    }

    /// The rows of each open task that wait for what they name; of a paused task, those that named anything.
    fn waiting(&self) -> BTreeMap<String, BTreeSet<String>> {
        let of = |task: &Task| {
            let waits = |row: &&Row| {
                let needed = self.waits.needed(&task.id, row);
                let come = needed.iter().all(|one| one.stands == Stands::Done);
                !come || task.paused.is_some() && !needed.is_empty()
            };
            self.rows(task).filter(waits).map(|row| row.id().to_owned()).collect()
        };
        self.open().map(|task| (task.id.clone(), of(task))).collect()
    }

    /// What rows wait for and never comes.
    fn never(&self) -> BTreeSet<Never> {
        let mut found = BTreeSet::new();
        for task in self.open() {
            for row in self.rows(task) {
                for one in self.waits.needed(&task.id, row) {
                    if one.stands.never() {
                        found.insert(Never {
                            task: task.id.clone(),
                            name: one.need.text,
                            stands: one.stands,
                            row: row.id().to_owned(),
                        });
                    }
                }
            }
        }
        found
    }

    /// Who hears of `task`'s rows.
    fn lead<'t>(&self, task: &'t Task) -> &'t str {
        task.standing_lead(&self.roster).unwrap_or(MANAGER)
    }

    /// Each end of a row that `task`'s log has, oldest first, with the member who ended it.
    fn ends(task: &Task) -> impl DoubleEndedIterator<Item = (&Finished, &str)> {
        task.events.iter().filter_map(|event| match &event.body {
            Body::Finished(finished) => Some((finished, task.member_id(&event.session))),
            _ => None,
        })
    }

    /// The last end of the row that `need` of a row of `task` names.
    fn end(&self, task: &Task, need: &Need) -> Option<&Finished> {
        let of = need.task.as_ref().map_or(task.id.as_str(), TaskId::as_str);
        let task = self.tasks.iter().find(|one| one.id == of)?;
        Look::ends(task)
            .rev()
            .find(|(end, _)| end.row == need.row)
            .map(|(end, _)| end)
    }

    /// What `row` of `task` waited for, a line each with what it left.
    fn came(&self, task: &Task, row: &Row) -> String {
        let needed = self.waits.needed(&task.id, row);
        if needed.is_empty() {
            return "The plan names nothing more to wait for.\n".to_owned();
        }
        let line = |need: &Need| {
            let left = self.end(task, need).map(|end| end.results.join(", "));
            match left.filter(|left| !left.is_empty()) {
                Some(left) => format!("- `{}` is done: {left}\n", need.text),
                None => format!("- `{}` is done.\n", need.text),
            }
        };
        needed.iter().map(|one| line(&one.need)).collect()
    }

    /// Who hears that `row` of `task` waits no more.
    fn opened(&self, task: &Task, row: &Row, offers: &impl Offering) -> Result<Vec<Tell>, Refusal> {
        let (id, name, came) = (&task.id, row.id(), self.came(task, row));
        let lead = |text: String| vec![Tell::notice(self.lead(task), text, Wake::Now)];
        if let Some(Wait::State(state)) = self.waits.wait(id, row) {
            return Ok(lead(format!(
                "What {id} row `{name}` names has come, and its state still holds it: `{state}`. Open it, or leave it \
                 held.\n{came}"
            )));
        }
        if row.free_for().is_some() {
            let offered = offers.offers(task, row)?;
            return Ok(match offered.is_empty() {
                true => lead(format!(
                    "{id} row `{name}` waits for nothing now and is free, and no member can take it: send it to \
                     one.\n{came}"
                )),
                false => offered,
            });
        }
        let text = format!(
            "{id} row `{name}` waits for nothing now: go on with it.\n{came}{}",
            Row::cut(&row.label)
        );
        let owners = self.roster.members().iter().filter(|one| row.owned_by(&one.name));
        let tells: Vec<Tell> = owners
            .map(|owner| Tell::notice(&owner.session, text.clone(), Wake::Now))
            .collect();
        Ok(match tells.is_empty() {
            true => lead(format!(
                "{id} row `{name}` waits for nothing now, and nobody of the staff owns it.\n{came}"
            )),
            false => tells,
        })
    }

    /// The question to a lead for each name of `never` that no row waited for in vain before.
    fn in_vain(&self, never: &BTreeSet<Never>) -> Vec<Tell> {
        let mut grouped: BTreeMap<(&str, &str, Stands), Vec<&str>> = BTreeMap::new();
        for one in never {
            let key = (one.task.as_str(), one.name.as_str(), one.stands);
            grouped.entry(key).or_default().push(&one.row);
        }
        let ask = |((id, name, stands), rows): ((&str, &str, Stands), Vec<&str>)| {
            let task = self.open().find(|task| task.id == id)?;
            let why = match stands {
                Stands::Left => "stands open in a closed task".to_owned(),
                Stands::Open | Stands::Done | Stands::Unknown => "is a row of no plan".to_owned(),
                Stands::Dropped => match self.end(task, &Need::of(name)).and_then(|end| end.dropped.as_deref()) {
                    Some(why) => format!("was given up ({why})"),
                    None => "was given up".to_owned(),
                },
            };
            let rows: Vec<String> = rows.iter().map(|row| format!("`{row}`")).collect();
            let text = format!(
                "{id}: `{name}` {why}, and {} waits for it still. Name what comes in its place, take the name out, or \
                 give the row up as well.",
                rows.join(", ")
            );
            Some(Tell::ask(self.lead(task), text, Wake::Now))
        };
        grouped.into_iter().filter_map(ask).collect()
    }

    /// The ends of rows past the first `heard` of each task, for its lead, but for those the lead ended.
    fn ended(&self, heard: &BTreeMap<String, usize>) -> Vec<Tell> {
        let mut tells = Vec::new();
        for task in self.open() {
            let lead = self.lead(task);
            let from = heard.get(&task.id).copied().unwrap_or_default();
            for (end, by) in Look::ends(task).skip(from).filter(|(_, by)| *by != lead) {
                let by = task.name_of(by, &self.roster);
                let text = match &end.dropped {
                    Some(why) => format!("{} row `{}` was given up by {by}: {why}", task.id, end.row),
                    None => {
                        let left: String = end.results.iter().map(|result| format!("\n- {result}")).collect();
                        format!("{} row `{}` is done, says {by}. It leaves:{left}", task.id, end.row)
                    }
                };
                tells.push(Tell::notice(lead, text, Wake::Ride));
            }
        }
        tells
    }

    /// What each lead hears at the first pass: which of its rows stand still though what they name has come, and which
    /// wait for what never comes.
    fn first(&self) -> Vec<Tell> {
        let mut lists: BTreeMap<&str, String> = BTreeMap::new();
        for task in self.open().filter(|task| task.paused.is_none()) {
            for row in self.rows(task) {
                let needed = self.waits.needed(&task.id, row);
                let named: Vec<String> = needed.iter().map(ToString::to_string).collect();
                let still = match needed.iter().any(|one| one.stands.never()) {
                    true => "never comes",
                    false if needed.is_empty() => continue,
                    false if needed.iter().any(|one| one.stands == Stands::Open) => continue,
                    false => "has come",
                };
                *lists.entry(self.lead(task)).or_default() += &format!(
                    "- {} `{}`, {}: {} {still}\n",
                    task.id,
                    row.id(),
                    row.state.as_deref().unwrap_or("no state"),
                    named.join(", ")
                );
            }
        }
        let list = |(lead, rows)| {
            let text = format!("Unfinished rows whose wait is over, or never ends:\n{rows}");
            Tell::notice(lead, text, Wake::Now)
        };
        lists.into_iter().map(list).collect()
    }
}

impl<O: Offering> Duty for Resolved<O> {
    const NAME: &'static str = "resolved";
    type Told = ResolvedTold;
    type Error = ResolvedError;

    fn every(&self, _: Timestamp) -> Duration {
        PACE
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(PlanNews {
            store: Arc::clone(&self.store),
            room: Arc::clone(&self.room),
            moves: None,
            seen: None,
        })))
    }

    fn pass(&mut self, told: &mut ResolvedTold, _: Timestamp) -> Result<Vec<Tell>, ResolvedError> {
        let look = Look::of(&self.store)?;
        let (waiting, never) = (look.waiting(), look.never());
        let mut tells = Vec::new();
        match &told.waiting {
            None => tells.extend(look.first()),
            Some(before) => {
                for task in look.open() {
                    let (Some(before), Some(now)) = (before.get(&task.id), waiting.get(&task.id)) else {
                        continue;
                    };
                    for row in look.rows(task) {
                        if before.contains(row.id()) && !now.contains(row.id()) {
                            tells.extend(look.opened(task, row, &self.offers)?);
                        }
                    }
                }
                tells.extend(look.in_vain(&never.difference(&told.never).cloned().collect()));
                tells.extend(look.ended(&told.ended));
            }
        }
        let ends = look.open().map(|task| (task.id.clone(), Look::ends(task).count()));
        *told = ResolvedTold {
            waiting: Some(waiting),
            never,
            ended: ends.collect(),
        };
        Ok(tells)
    }
}

/// How the open tasks' plans stand: each one's file, and whether the owner paused the task.
type Plans = BTreeMap<String, (Option<FileStamp>, bool)>;

/// What wakes the duty: another text of an open task's plan, or a task opened, closed, paused or let go on.
struct PlanNews {
    store: Arc<ReadStore>,
    room: Arc<Room>,
    /// How many changes of the store the last look followed.
    moves: Option<u64>,
    /// None before the first look, and after one that failed, which the pass tells of.
    seen: Option<Plans>,
}

impl PlanNews {
    fn plans(&self) -> Result<Plans, StoreError> {
        let stands = |task: &Arc<Task>| {
            let path = self.store.root().join(&task.id).join(TaskFile::Plan.to_string());
            let stamp = FileStamp::of(&path).map_err(|source| StoreError::Io { path, source })?;
            Ok((task.id.clone(), (stamp, task.paused.is_some())))
        };
        let tasks = self.store.tasks()?.tasks;
        tasks.iter().filter(|task| task.open()).map(stands).collect()
    }
}

impl News for PlanNews {
    fn wait(&mut self) -> io::Result<()> {
        loop {
            let seen = self.moves;
            let moves = self.room.wait(Instant::now() + IDLE, |_| {
                let moves = self.room.moves(Part::Store);
                (seen != Some(moves)).then_some(moves)
            });
            if moves.is_none() {
                continue;
            }
            self.moves = moves;
            let plans = self.plans().ok();
            if plans.is_none() || plans != self.seen {
                self.seen = plans;
                return Ok(());
            }
        }
    }
}
