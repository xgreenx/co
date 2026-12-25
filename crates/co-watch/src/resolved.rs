//! The one place that offers a plan row: each free row that nobody could take at the last pass and somebody can now.
//! The owners of a row that waits no more hear what came, and a task's lead hears which of its rows ended and which
//! wait for something that never comes, or are held for something that ended. An ask parked until such a thing comes
//! back to its member's queue.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use co_core::{Body, FileStamp, Finished, MANAGER, PrState, Refusal, TaskId};
use co_messages::messages::mailroom::MailroomError;
use co_messages::messages::record::Wake;
use co_messages::messages::room::{Part, Room};
use co_store::raised::{Answer, TaskQuestions, TellsQuestions as _};
use co_store::roster::{Roster, RosterError};
use co_store::store::{ReadStore, StoreError};
use co_store::task::{Task, TaskFile, Tasks as _};
use co_store::{Need, Needed, Row, RowState, Stands, Wait, Waits, What};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::day::NextDay as _;
use crate::duty::{Duty, News, Tell};

/// How long the duty sleeps where nothing it hears of brings a pass.
const PACE: Duration = Duration::from_secs(60 * 60);
/// How long one wait for a change of the store lasts.
const IDLE: Duration = Duration::from_secs(24 * 60 * 60);

/// Whom an offer of a free row reaches.
pub enum Offer {
    /// These hear it.
    Told(Vec<Tell>),
    /// Each member who can take it is at work.
    AtWork,
    /// No member of the staff can ever take it, with why, where there is more to say.
    Nobody(Option<String>),
}

/// A free row that somebody can take now.
pub struct Vacancy<'l> {
    /// Its task.
    pub task: &'l Task,
    /// The row.
    pub row: &'l Row,
    /// The member who had it when it came free, by name.
    pub had: Option<&'l str>,
}

/// Offers free rows to the members who can take them.
pub trait Offering: Send + 'static {
    /// The offer of each of `rows` now, in their order.
    fn offers(&self, rows: &[Vacancy<'_>]) -> Result<Vec<Offer>, Refusal>;
}

/// The duty: one pass at each change of an open task's plan.
pub struct Resolved<O> {
    /// The tasks, their plans and the roster.
    pub store: Arc<ReadStore>,
    /// Counts the changes of the store.
    pub room: Arc<Room>,
    /// Who hears of a free row.
    pub offers: O,
    /// Whether the last pass left a free row whose takers are all at work: the news follows the sessions then.
    pub owes: Arc<AtomicBool>,
    /// The least time between two passes that a change of the sessions brings: they change every few seconds.
    pub rest: Duration,
}

/// What the duty keeps between passes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolvedTold {
    /// How each row of each open task stood at the last pass, by its id; none before the first.
    #[serde(default)]
    rows: Option<Marks>,
    /// The rows that waited, as a record without `rows` has them: every other row of it was offered before.
    #[serde(default, skip_serializing)]
    waiting: Option<Rows>,
    /// The free rows of each open task whose offer nobody heard yet, by their ids.
    #[serde(default)]
    owed: Rows,
    /// Who had each row of `owed` when it came free, by name, where somebody had it.
    #[serde(default)]
    had: Names,
    /// What rows waited for then and never comes.
    #[serde(default)]
    never: BTreeSet<Never>,
    /// The holds whose lead heard that all they name has ended.
    #[serde(default)]
    lapsed: BTreeSet<Lapsed>,
    /// How many ends of its rows each task's lead heard of.
    #[serde(default)]
    ended: BTreeMap<String, usize>,
    /// The tasks the owner had paused.
    #[serde(default)]
    paused: BTreeSet<String>,
}

/// Rows of open tasks, by the task and their ids.
type Rows = BTreeMap<String, BTreeSet<String>>;

/// A member's name for rows of open tasks, by the task and their ids.
type Names = BTreeMap<String, BTreeMap<String, String>>;

/// The free rows whose takers are all at work.
#[derive(Default)]
struct Unheard {
    rows: Rows,
    /// Who had each when it came free.
    had: Names,
}

/// How the rows of each open task stand, by the task and the row's id.
type Marks = BTreeMap<String, BTreeMap<String, Mark>>;

/// How a row stood at a pass, as far as the next one tells of a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Mark {
    /// What it names has not come.
    Waits,
    /// Its state, its paused task or a second row of its name keeps everybody from it.
    Held,
    /// The member of this name took it.
    Taken(String),
    /// Whoever this owner cell names can begin it.
    Ready(String),
}

impl ResolvedTold {
    /// How the rows stood at the last pass, where they stand as `now` says at this one.
    fn before(&self, now: &Marks) -> Option<Marks> {
        if self.rows.is_some() {
            return self.rows.clone();
        }
        let waiting = self.waiting.as_ref()?;
        let mut before = now.clone();
        for (task, ids) in waiting {
            let rows = before.entry(task.clone()).or_default();
            rows.extend(ids.iter().map(|id| (id.clone(), Mark::Waits)));
        }
        Some(before)
    }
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

/// A row that a person holds, with words that name only what has ended since.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Lapsed {
    task: String,
    row: String,
    /// Its state, with those words.
    state: String,
    /// How what they name ended, a line each.
    ended: Vec<String>,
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
    /// The return of a parked ask did not log.
    #[error(transparent)]
    Log(#[from] MailroomError),
    /// Nobody could tell how the questions of the open tasks stand.
    #[error("the questions of the open tasks did not read: {0}")]
    Questions(Refusal),
    /// Nobody could tell who takes a free row.
    #[error(transparent)]
    Offers(#[from] Refusal),
}

/// The open tasks and their plans as one pass reads them.
struct Look {
    tasks: Vec<Arc<Task>>,
    roster: Roster,
    waits: Waits,
    /// The open tasks' questions, with their answers.
    questions: TaskQuestions,
    /// What asks are parked until, and how it stands.
    parked: Vec<Needed>,
}

impl Look {
    fn of(store: &ReadStore, room: &Room, now: Timestamp) -> Result<Look, ResolvedError> {
        let tasks = store.tasks()?.tasks;
        let open: Vec<TaskId> = tasks
            .iter()
            .filter(|task| task.open())
            .filter_map(|task| task.id.parse().ok())
            .collect();
        let questions = room.of(&open).map_err(ResolvedError::Questions)?;
        let needs: Vec<Need> = room.read(|mailroom| mailroom.needs().cloned().collect());
        let waits = Waits::with(&tasks, |id| store.text(id, TaskFile::Plan), now, &questions, &needs)?;
        Ok(Look {
            parked: needs.into_iter().map(|need| waits.alone(need)).collect(),
            roster: Roster::of(store)?,
            tasks,
            waits,
            questions,
        })
    }

    fn open(&self) -> impl Iterator<Item = &Task> {
        self.tasks.iter().map(|task| &**task).filter(|task| task.open())
    }

    /// The unfinished rows of `task`.
    fn rows(&self, task: &Task) -> impl Iterator<Item = &Row> {
        self.waits.rows(&task.id).iter().filter(|row| row.unfinished())
    }

    /// How each row stands. No row of a paused task can be begun.
    fn marks(&self) -> Marks {
        let of = |task: &Task| {
            let (mut ids, mut twice) = (BTreeSet::new(), BTreeSet::new());
            for row in self.waits.rows(&task.id) {
                if !ids.insert(row.id()) {
                    twice.insert(row.id());
                }
            }
            let mark = |row: &Row| match twice.contains(row.id()) {
                true => Mark::Held,
                false => self.mark(task, row),
            };
            self.rows(task).map(|row| (row.id().to_owned(), mark(row))).collect()
        };
        self.open().map(|task| (task.id.clone(), of(task))).collect()
    }

    fn mark(&self, task: &Task, row: &Row) -> Mark {
        let needed = self.waits.needed(&task.id, row);
        let come = needed.iter().all(|one| one.stands == Stands::Done);
        if !come || task.paused.is_some() && !needed.is_empty() {
            return Mark::Waits;
        }
        if task.paused.is_some() {
            return Mark::Held;
        }
        match self.waits.state(&task.id, row) {
            RowState::Taken(by) | RowState::InReview { by, .. } => Mark::Taken(by.to_owned()),
            RowState::Ready(Some(cell)) => Mark::Ready(cell.to_string()),
            RowState::Ready(None) | RowState::Held(_) | RowState::Waits { .. } | RowState::Done | RowState::Dropped => {
                Mark::Held
            }
        }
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

    /// The rows held for what has ended. A name that nobody can follow, as a request no task links, ends no hold.
    fn lapsed(&self) -> BTreeSet<Lapsed> {
        let mut found = BTreeSet::new();
        for task in self.open().filter(|task| task.paused.is_none()) {
            for row in self.rows(task) {
                let named = self.waits.held_for(row);
                let over = |one: &Needed| !matches!(one.stands, Stands::Open | Stands::Unknown);
                if named.is_empty() || !named.iter().all(over) {
                    continue;
                }
                let line = |one: &Needed| match one.stands {
                    Stands::Dropped => format!("- `{}` was closed without a merge.", one.need.text),
                    _ => self.ended_so(task, &one.need),
                };
                found.insert(Lapsed {
                    task: task.id.clone(),
                    row: row.id().to_owned(),
                    state: row.state.clone().unwrap_or_default(),
                    ended: named.iter().map(line).collect(),
                });
            }
        }
        found
    }

    /// Asks the lead of each of `lapsed` to let the row go on, or to say what holds it now.
    fn let_go<'l>(&self, lapsed: impl Iterator<Item = &'l Lapsed>) -> Vec<Tell> {
        let ask = |one: &Lapsed| {
            let task = self.open().find(|task| task.id == one.task)?;
            let text = format!(
                "{} row `{}` is held for what has ended: {}\n{}\nWrite `open` as its state, or what holds it now.",
                one.task,
                one.row,
                one.state,
                one.ended.join("\n")
            );
            Some(Tell::ask(self.lead(task), text, Wake::Now))
        };
        lapsed.filter_map(ask).collect()
    }

    /// Who hears of `task`'s rows.
    fn lead<'t>(&self, task: &'t Task) -> &'t str {
        task.standing_lead(&self.roster).unwrap_or(MANAGER)
    }

    /// Each end of a row that `task`'s log has, oldest first, with the member who ended it.
    fn ends(task: &Task) -> impl DoubleEndedIterator<Item = (&Finished, &str)> {
        task.events.iter().filter_map(|event| match &event.body {
            Body::Finished(finished) => Some((&**finished, task.member_id(&event.session))),
            _ => None,
        })
    }

    /// The last end of the row that `need` of a row of `task` names.
    fn end(&self, task: &Task, need: &Need) -> Option<&Finished> {
        let (of, id) = need.row(&task.id)?;
        let task = self.tasks.iter().find(|one| one.id == of)?;
        Look::ends(task)
            .rev()
            .find(|(end, _)| end.row == id)
            .map(|(end, _)| end)
    }

    /// What `row` of `task` waited for, a line each with what it left.
    fn came(&self, task: &Task, row: &Row) -> String {
        let needed = self.waits.needed(&task.id, row);
        if needed.is_empty() {
            return "The plan names nothing more to wait for.\n".to_owned();
        }
        needed.iter().map(|one| self.ended_so(task, &one.need) + "\n").collect()
    }

    /// How `need` of a row of `task` ended, with what it left, as a line of a list.
    fn ended_so(&self, task: &Task, need: &Need) -> String {
        let how = match &need.what {
            What::Question { id, .. } if matches!(self.questions.answer(id), Some(Answer::TakenBack)) => {
                "was taken back"
            }
            what => what.come(),
        };
        let left = match &need.what {
            What::Question { id, .. } => self.questions.answer(id).and_then(Answer::words).map(str::to_owned),
            _ => self.end(task, need).map(|end| end.results.join(", ")),
        };
        match left.filter(|left| !left.is_empty()) {
            Some(left) => format!("- `{}` {how}: {left}", need.text),
            None => format!("- `{}` {how}.", need.text),
        }
    }

    /// A notice to `task`'s lead.
    fn to_lead(&self, task: &Task, text: String) -> Vec<Tell> {
        vec![Tell::notice(self.lead(task), text, Wake::Now)]
    }

    /// A notice to each member of the staff who owns `row`.
    fn to_owners(&self, row: &Row, text: &str) -> Vec<Tell> {
        let owners = self.roster.members().iter().filter(|one| row.owned_by(&one.name));
        owners
            .map(|owner| Tell::notice(&owner.session, text.to_owned(), Wake::Now))
            .collect()
    }

    /// Who hears that `row` of `task`, which is free for no role, waits no more.
    fn opened(&self, task: &Task, row: &Row) -> Vec<Tell> {
        let (id, name, came) = (&task.id, row.id(), self.came(task, row));
        if let Some(Wait::State(state)) = self.waits.wait(id, row) {
            let text = format!(
                "What {id} row `{name}` names has come, and its state still holds it: `{state}`. Open it, or leave it \
                 held.\n{came}"
            );
            return self.to_lead(task, text);
        }
        let text = format!(
            "{id} row `{name}` waits for nothing now: go on with it.\n{came}{}",
            Row::cut(&row.label)
        );
        match self.to_owners(row, &text) {
            tells if tells.is_empty() => {
                let text = format!("{id} row `{name}` waits for nothing now, and nobody of the staff owns it.\n{came}");
                self.to_lead(task, text)
            }
            tells => tells,
        }
    }

    /// Whether `row` can be taken by a role and could not be as `before` has it, or as `owed` says nobody heard it yet.
    fn newly_free(row: &Row, mark: &Mark, before: Option<&Mark>, owed: bool) -> bool {
        matches!(mark, Mark::Ready(_)) && row.free_for().is_some() && (owed || before != Some(mark))
    }

    /// Who hears of the rows that stand otherwise than `before` says, the free ones offered by `offers`; those of
    /// `told` that nobody heard are offered again. With them the free rows whose takers are all at work.
    fn turned(
        &self,
        marks: &Marks,
        before: &Marks,
        told: &ResolvedTold,
        offers: &impl Offering,
    ) -> Result<(Vec<Tell>, Unheard), Refusal> {
        let (mut tells, mut free) = (Vec::new(), Vec::new());
        for task in self.open() {
            let goes_on = task.paused.is_none() && told.paused.contains(&task.id);
            for row in self.rows(task) {
                let id = row.id();
                let Some(mark) = marks.get(&task.id).and_then(|rows| rows.get(id)) else {
                    continue;
                };
                let was = before.get(&task.id).and_then(|rows| rows.get(id));
                let unheard = told.owed.get(&task.id).is_some_and(|rows| rows.contains(id));
                let had = match was {
                    Some(Mark::Taken(by)) => Some(by),
                    _ if unheard => told.had.get(&task.id).and_then(|rows| rows.get(id)),
                    _ => None,
                }
                .map(String::as_str);
                match (was, mark) {
                    _ if Look::newly_free(row, mark, was, unheard) => free.push(Vacancy { task, row, had }),
                    (Some(Mark::Waits), Mark::Held | Mark::Taken(_) | Mark::Ready(_)) => {
                        tells.extend(self.opened(task, row));
                    }
                    (Some(Mark::Held), Mark::Ready(_)) if row.free_for().is_none() && goes_on => {
                        let text = format!(
                            "{} goes on, and its row `{id}` is yours to begin.\n{}",
                            task.id,
                            Row::cut(&row.label)
                        );
                        // Each member of the task hears that it goes on from the owner's word itself.
                        let mut owners = self.to_owners(row, &text);
                        owners.retain(|tell| !task.members.contains_key(&tell.address));
                        tells.extend(owners);
                    }
                    (Some(Mark::Taken(by)), Mark::Ready(_)) if row.free_for().is_none() => {
                        let text = format!(
                            "{} row `{id}` was let go by {by}: it is yours to begin.\n{}",
                            task.id,
                            Row::cut(&row.label)
                        );
                        tells.extend(self.to_owners(row, &text));
                    }
                    _ => {}
                }
            }
        }
        let mut unheard = Unheard::default();
        if free.is_empty() {
            return Ok((tells, unheard));
        }
        // The first offer is the one that a member at rest reads first.
        free.sort_by(|one: &Vacancy<'_>, other| {
            let rows = || one.task.by_row_orbit(one.row, other.row);
            one.task.by_orbit(other.task).then_with(rows)
        });
        for (one, offer) in free.iter().zip(offers.offers(&free)?) {
            let (task, id) = (one.task, one.row.id());
            match offer {
                Offer::Told(heard) => tells.extend(heard),
                Offer::AtWork => {
                    unheard.rows.entry(task.id.clone()).or_default().insert(id.to_owned());
                    if let Some(had) = one.had {
                        let names = unheard.had.entry(task.id.clone()).or_default();
                        names.insert(id.to_owned(), had.to_owned());
                    }
                }
                Offer::Nobody(why) => {
                    let why = why.map(|why| format!("\n{why}")).unwrap_or_default();
                    let text = format!(
                        "{} row `{id}` is free, and no member can take it: send it to one.{why}",
                        task.id
                    );
                    tells.extend(self.to_lead(task, text));
                }
            }
        }
        Ok((tells, unheard))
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
            let need = Need::of(name);
            let request = matches!(need.what, What::Request(_));
            let answer = match &need.what {
                What::Question { id, .. } => Some(self.questions.answer(id).and_then(Answer::words).unwrap_or("")),
                _ => None,
            };
            let why = match stands {
                Stands::Unknown if let What::Draft(repo) = &need.what => format!(
                    "is the page of a draft, which gets another address once it is published (`release:{repo}@<tag>` names it \
                     by the tag it will have)"
                ),
                Stands::Dropped if request => "was closed without a merge".to_owned(),
                Stands::Unknown if request => "is linked in no task, so nobody hears of its merge".to_owned(),
                Stands::Dropped if let Some(words) = answer => format!("was answered otherwise ({words})"),
                Stands::Unknown if answer.is_some() => "was asked in no open task".to_owned(),
                Stands::TakenBack => "was taken back by its asker".to_owned(),
                Stands::Unjudged => {
                    "was answered with no words kept to judge it by: read its answer, and take the name out where \
                     it is the one the row waits for"
                        .to_owned()
                }
                Stands::Left => "stands open in a closed task".to_owned(),
                Stands::Open | Stands::Done | Stands::Unknown => "is a row of no plan".to_owned(),
                Stands::Dropped => match self.end(task, &need).and_then(|end| end.dropped.as_deref()) {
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

    /// A day that a row names begins with no change of the store.
    fn every(&self, now: Timestamp) -> Duration {
        PACE.min(now.until_next_day())
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(PlanNews {
            store: Arc::clone(&self.store),
            room: Arc::clone(&self.room),
            owes: Arc::clone(&self.owes),
            rest: self.rest,
            due: None,
            moves: None,
            seen: None,
        })))
    }

    fn pass(&mut self, told: &mut ResolvedTold, now: Timestamp) -> Result<Vec<Tell>, ResolvedError> {
        let look = Look::of(&self.store, &self.room, now)?;
        self.room.meet(&look.parked, now.into())?;
        let (marks, never, lapsed) = (look.marks(), look.never(), look.lapsed());
        let (mut tells, owed) = match told.before(&marks) {
            None => (look.first(), Unheard::default()),
            Some(before) => {
                let (mut tells, owed) = look.turned(&marks, &before, told, &self.offers)?;
                tells.extend(look.in_vain(&never.difference(&told.never).cloned().collect()));
                tells.extend(look.ended(&told.ended));
                (tells, owed)
            }
        };
        tells.extend(look.let_go(lapsed.difference(&told.lapsed)));
        let ends = look.open().map(|task| (task.id.clone(), Look::ends(task).count()));
        let paused = look.open().filter(|task| task.paused.is_some());
        self.owes.store(!owed.rows.is_empty(), Ordering::SeqCst);
        *told = ResolvedTold {
            rows: Some(marks),
            waiting: None,
            owed: owed.rows,
            had: owed.had,
            never,
            lapsed,
            ended: ends.collect(),
            paused: paused.map(|task| task.id.clone()).collect(),
        };
        Ok(tells)
    }
}

/// What a pass reads, as far as a change of it is news.
#[derive(PartialEq)]
struct Seen {
    /// Each open task's plan file, and whether the owner paused the task.
    plans: BTreeMap<String, (Option<FileStamp>, bool)>,
    /// How many pull requests the tasks link, how many of these are settled, how many merged, and how many
    /// releases are out.
    outside: [usize; 4],
}

/// How many changes were counted: of the store, of the sessions while these count, and the ends of questions; and what
/// asks are parked until.
#[derive(Clone, PartialEq)]
struct Followed {
    parked: BTreeSet<String>,
    store: u64,
    sessions: Option<u64>,
    questions: usize,
}

/// What wakes the duty: another text of an open task's plan, a task opened, closed, paused or let go on, a pull
/// request linked, settled or opened again, a release published, a question ended, or an ask parked until another thing
/// than before. While a free row waits for a member at rest, a change of the sessions too, once in `rest`.
struct PlanNews {
    store: Arc<ReadStore>,
    room: Arc<Room>,
    owes: Arc<AtomicBool>,
    rest: Duration,
    /// When a change of the sessions may bring the next pass; none before one did.
    due: Option<Instant>,
    /// How many changes the last look followed.
    moves: Option<Followed>,
    /// None before the first look, and after one that failed, which the pass tells of.
    seen: Option<Seen>,
}

impl PlanNews {
    fn look(&self) -> Result<Seen, StoreError> {
        let stands = |task: &Arc<Task>| {
            let path = self.store.root().join(&task.id).join(TaskFile::Plan.to_string());
            let stamp = FileStamp::of(&path).map_err(|source| StoreError::Io { path, source })?;
            Ok((task.id.clone(), (stamp, task.paused.is_some())))
        };
        let tasks = self.store.tasks()?.tasks;
        let plans = tasks.iter().filter(|task| task.open()).map(stands);
        let settled = tasks.iter().flat_map(|task| task.settled.values());
        let merged = settled.clone().filter(|settled| settled.body.state == PrState::Merged);
        Ok(Seen {
            plans: plans.collect::<Result<_, StoreError>>()?,
            outside: [
                tasks.iter().map(|task| task.prs.len()).sum(),
                settled.count(),
                merged.count(),
                tasks.iter().map(|task| task.published.len()).sum(),
            ],
        })
    }
}

impl News for PlanNews {
    fn wait(&mut self) -> io::Result<()> {
        loop {
            let (seen, now) = (self.moves.clone(), Instant::now());
            let resting = self.due.filter(|due| *due > now);
            let moves = self.room.wait(resting.unwrap_or(now + IDLE), |mailroom| {
                // A pass on another thread may begin to owe an offer while this waits.
                let owes = self.owes.load(Ordering::SeqCst);
                let followed = seen.as_ref().and_then(|seen| seen.sessions);
                let moves = Followed {
                    parked: mailroom.needs().map(|need| need.text.clone()).collect(),
                    store: self.room.moves(Part::Store),
                    // A change that comes while they rest stays unseen, so it is news once they are due.
                    sessions: match resting {
                        Some(_) => followed.filter(|_| owes),
                        None => owes.then(|| self.room.moves(Part::Staff)),
                    },
                    questions: mailroom.questions().ends(),
                };
                (seen.as_ref() != Some(&moves)).then_some(moves)
            });
            let Some(moves) = moves else {
                continue;
            };
            let rests = moves.sessions.is_some() && moves.sessions != seen.as_ref().and_then(|seen| seen.sessions);
            let ended = seen.as_ref().is_some_and(|seen| seen.questions != moves.questions);
            let parked = seen.is_some_and(|seen| !moves.parked.is_subset(&seen.parked));
            self.moves = Some(moves);
            if rests {
                self.due = Some(Instant::now() + self.rest);
            }
            let look = self.look().ok();
            if rests || ended || parked || look.is_none() || look != self.seen {
                self.seen = look;
                return Ok(());
            }
        }
    }
}
