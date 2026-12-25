//! The rows their member works on no more. One whose member left the staff or is set to off is free again at once. Where
//! nothing shows work on a row for a day, its member is asked, and the row is free again once the question stood open for
//! a day. While another of its role rests, 4 hours and one take the place of the two days. A day is 24 hours in which the member could work: none counts in which nobody did, the owner held all work, or
//! the member was at its plan's limit or stuck at a question in its window. One that stood at a question there for a day
//! by the clock keeps its rows, and the leads of their tasks hear it. The log says what `co` knows of the work, the member
//! and the task's lead hear it, and the duty over the rows that wait no more offers it.

mod clones;
mod still;

use std::collections::{BTreeMap, BTreeSet};
use std::mem;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use co_core::{At, Body, CommandRunner, Event, Left, MANAGER, Presence, Refusal, StaffRow, TaskId, WATCHER};
use co_messages::messages::record::Wake;
use co_messages::msg::notices::{NoticeError, WatcherSends};
use co_run::{Entry, Runs, RunsError};
use co_store::raised::{Stands, TaskQuestions, TellsQuestions as _};
use co_store::roster::{Roster, RosterError};
use co_store::store::{ReadStore, StoreError};
use co_store::task::{Task, TaskFile, Tasks as _};
use co_store::{OwnerCell, Row, Waits};
use co_usage::stamp::UtcDay as _;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::duty::{Duty, Tell};
use crate::rowfree::clones::{Clones, Worked};
use crate::rowfree::still::Still;
use crate::unbegun::Attendance;

/// How long a member could work and nothing shows work on its row until it is asked, and how long the question stands
/// until the row is free.
const QUIET: SignedDuration = SignedDuration::from_hours(24);
/// The same while another of its member's role rests.
const WANTED: SignedDuration = SignedDuration::from_hours(4);
/// How long the question of a wanted row stands open before the row is free again.
const ANSWER: SignedDuration = SignedDuration::from_hours(1);
/// A member rests once it idles for so long with no row to work on: one between two turns doesn't.
const RESTS: SignedDuration = SignedDuration::from_mins(15);
/// How often the duty looks.
const PACE: Duration = Duration::from_secs(60 * 60);

/// Where the duty reads which members their plan keeps from work.
pub trait Limits: Attendance {
    /// Whether the last turn of `member`, which waits now, ended on its plan's usage limit.
    fn limited(&self, member: &StaffRow) -> bool;
}

/// Gives a row back that its member works on no more.
pub trait TakesBack: Send + 'static {
    /// Writes into the plan of `task` the owner cell that the take of `left.name` at `taken` replaced, and `left` into
    /// its log; refused where that take no longer holds the row.
    fn take_back(&self, task: &TaskId, taken: Option<At>, left: Left) -> Result<(), Refusal>;
}

/// The duty: one pass an hour over the taken rows of the open tasks.
pub struct Rowfree<A, B> {
    /// The tasks, their plans and the roster.
    pub store: Arc<ReadStore>,
    /// Asks a member and takes the question back, over the log that holds the open questions.
    pub sends: WatcherSends,
    /// What each standing member does.
    pub attendance: A,
    /// Who gives a row back.
    pub gives: B,
    /// The queue's runs.
    pub runs: Runs,
    /// The folder of the members' work folders.
    pub work: PathBuf,
    /// Asks git about the clones there.
    pub runner: Arc<dyn CommandRunner + Send + Sync>,
    /// The `co` a take line names.
    pub co: PathBuf,
}

/// What the duty keeps between passes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RowfreeTold {
    /// How many rows given back each open task's log had, whose members and leads heard of them; none before the first
    /// pass.
    #[serde(default)]
    heard: Option<BTreeMap<String, usize>>,
    /// The members asked about their rows, by task and row.
    #[serde(default)]
    asked: BTreeMap<String, BTreeMap<String, Asked>>,
    /// When the last pass looked.
    #[serde(default)]
    looked: Option<Timestamp>,
    /// When each member with a taken row could not work, by its name, as the passes found it.
    #[serde(default)]
    still: BTreeMap<String, Still>,
    /// Each member with a taken row that stands at a question in its window, by its name.
    #[serde(default)]
    stuck: BTreeMap<String, AtQuestion>,
}

/// A question in a member's window that holds its turn up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct AtQuestion {
    /// Since when, as the session's record says.
    since: Option<At>,
    /// When a pass first found it, for a record that says no moment.
    seen: Timestamp,
    /// Whether the leads heard of it.
    told: bool,
}

/// A member asked whether it still works on its row.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Asked {
    /// Its name.
    by: String,
    at: Timestamp,
    /// What it was asked.
    text: String,
    /// When a pass found it answered; none while it stands open.
    #[serde(default)]
    answered: Option<Timestamp>,
    /// Whether it was asked to answer within [`ANSWER`].
    #[serde(default)]
    wanted: bool,
}

/// What a pass finds of a taken row.
enum Found {
    /// Its member works on it, or said so.
    Worked(Option<Asked>),
    /// Its member is asked, now or before.
    Quiet(Asked, Option<Tell>),
    /// It is free again.
    Over(Left),
}

/// Why a pass told nothing.
#[derive(Debug, Error)]
pub enum RowfreeError {
    /// The tasks or a plan did not read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The roster did not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// The open questions or the staff list did not read.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// The queue's runs did not read.
    #[error(transparent)]
    Runs(#[from] RunsError),
    /// A question was not taken back.
    #[error(transparent)]
    Notice(#[from] NoticeError),
}

/// What a pass reads once for all rows.
struct Look {
    staff: Vec<StaffRow>,
    questions: TaskQuestions,
    waits: Waits,
    runs: Vec<Entry>,
    /// When nobody worked.
    still: Still,
    /// When each member with a taken row could not work, by its name.
    members: BTreeMap<String, Still>,
    /// Who rests, by role.
    rests: BTreeMap<String, BTreeSet<String>>,
    now: Timestamp,
}

/// A taken row, and what the store knows of its taker's work on it.
struct Taken<'l> {
    look: &'l Look,
    task: &'l Task,
    row: &'l Row,
    /// The taker's name.
    by: &'l str,
    /// Its session on the task; none where the task names it no more.
    session: Option<&'l str>,
    /// When it could not work.
    still: Still,
}

impl<'l> Taken<'l> {
    fn of(look: &'l Look, task: &'l Task, row: &'l Row) -> Option<Taken<'l>> {
        let Some(OwnerCell::Took { by, .. }) = row.cell() else {
            return None;
        };
        let named = task.names.iter().find(|(_, name)| *name == by);
        Some(Taken {
            look,
            task,
            row,
            by,
            session: named.map(|(session, _)| session.as_str()),
            still: look.still.and(look.members.get(by)),
        })
    }

    /// Whether something holds the row with its taker: what it waits for, a day of its own, an open request, or a
    /// question of its taker that nobody has answered. A request of the taker that names no row may be for this one.
    fn held(&self) -> bool {
        let Taken {
            look,
            task,
            row,
            session,
            ..
        } = self;
        let request = task.unsettled_links().any(|(pr, by)| match task.rows_of(pr) {
            [] => Some(by) == *session,
            named => named.iter().any(|named| named == row.id()),
        });
        let asks = |stands: &Stands| matches!(stands, Stands::Open { asker, .. } if Some(asker.as_str()) == *session);
        request
            || look.waits.wait(&task.id, row).is_some()
            || row.due().iter().any(|day| *day >= look.now.utc_day())
            || look.questions.asked(&task.id).any(|raised| asks(&raised.stands))
    }

    /// The taker on the staff; none once it left.
    fn taker(&self) -> Option<&'l StaffRow> {
        let known = |one: &&StaffRow| one.name == self.by || Some(one.session.as_str()) == self.session;
        self.look.staff.iter().find(known)
    }

    /// When the take was written; none for one that the log does not tell of.
    fn at(&self) -> Option<At> {
        self.task.row_takes.get(self.row.id()).map(|take| take.at)
    }

    /// The taker's last step in the task.
    fn step(&self) -> Option<&'l Event> {
        let own = |event: &&Event| Some(self.task.member_id(&event.session)) == self.session;
        self.task.events.iter().rfind(own)
    }

    /// The last run the taker asked for with the task.
    fn run(&self) -> Option<&'l Entry> {
        let own = |run: &&Entry| {
            let of = run.what.task.as_ref().map(ToString::to_string);
            run.what.owner == self.by && of.as_deref() == Some(&self.task.id)
        };
        self.look.runs.iter().rfind(own)
    }

    /// When the store and the queue last saw the taker at work on the task; none where the take is not known.
    fn seen(&self) -> Option<Timestamp> {
        let step = self.step().map(|step| step.at);
        let run = self.run().map(|run| run.ended.unwrap_or(run.added));
        [step, run]
            .into_iter()
            .flatten()
            .chain([self.at()?])
            .max()
            .map(Timestamp::from)
    }

    /// Another of the taker's role that rests.
    fn rests(&self) -> Option<&'l str> {
        let same = self.look.rests.get(&self.taker()?.role)?;
        same.iter().map(String::as_str).find(|name| *name != self.by)
    }

    /// Whether the taker could work since `last` for [`QUIET`], or for [`WANTED`] while another of its role rests.
    fn quiet(&self, last: Timestamp) -> bool {
        let long = if self.rests().is_some() { WANTED } else { QUIET };
        self.still.outside(last, self.look.now) >= long
    }

    /// Whether the taker had the time to answer that it was told.
    fn unanswered(&self, asked: &Asked) -> bool {
        let long = if asked.wanted && self.rests().is_some() {
            ANSWER
        } else {
            QUIET
        };
        self.still.outside(asked.at, self.look.now) >= long
    }

    /// What `co` knows of the work, with the clone that `clones` changed last, for the one who goes on with it.
    fn left(&self, because: String, clones: &Clones<'_>, worked: &[Worked]) -> Left {
        let newest = worked.iter().max_by_key(|clone| clone.last);
        let place = newest.and_then(|clone| {
            let failed = |error: &Refusal| tracing::warn!(row = self.row.id(), %error, "rowfree: a clone's branch");
            clones.place(clone).inspect_err(failed).ok()
        });
        let mut done: Vec<String> = place.iter().map(ToString::to_string).collect();
        if let Some(run) = self.run() {
            let end = run.end.as_ref().map_or("not ended".to_owned(), ToString::to_string);
            done.push(format!("run {} of `{}`: {end}", run.id, run.what.command.join(" ")));
        }
        if let Some(step) = self.step().filter(|step| !matches!(step.body, Body::Taken(_))) {
            done.push(format!("last step in the task: {} at {}", step.body.kind(), step.at));
        }
        Left {
            name: self.by.to_owned(),
            row: self.row.id().to_owned(),
            waits: Vec::new(),
            branch: place.and_then(|place| place.pushed),
            done: done.join("; "),
            left: String::new(),
            tried: String::new(),
            known: String::new(),
            changes: String::new(),
            because: Some(because),
        }
    }
}

/// The rows of a task that `co` gave back.
trait GivenBack {
    /// Those let-gos, oldest first.
    fn given_back(&self) -> impl Iterator<Item = &Left>;
}

impl GivenBack for Task {
    fn given_back(&self) -> impl Iterator<Item = &Left> {
        self.events.iter().filter_map(|event| match &event.body {
            Body::Left(left) if left.because.is_some() => Some(&**left),
            _ => None,
        })
    }
}

impl<A: Limits, B: TakesBack> Rowfree<A, B> {
    fn look(
        &self,
        open: &[Arc<Task>],
        all: &[Arc<Task>],
        told: &RowfreeTold,
        now: Timestamp,
    ) -> Result<Look, RowfreeError> {
        let ids: Vec<TaskId> = open.iter().filter_map(|task| task.id.parse().ok()).collect();
        let questions = self.sends.room.of(&ids)?;
        let steps = all.iter().flat_map(|task| &task.events);
        let steps = steps.filter(|step| step.session != WATCHER).map(|step| step.at.into());
        // No pass runs while a hold stands, so each is over.
        let mut still = Still::between(steps, now);
        for (from, to) in Roster::of(&*self.store)?.ended_holds {
            still.add(from.into(), to.into());
        }
        let staff = self.attendance.rows()?;
        let waits = Waits::of(all, |id| self.store.text(id, TaskFile::Plan), now, &questions)?;
        let rows = open.iter().flat_map(|task| waits.rows(&task.id));
        let takers = rows.filter(|row| row.unfinished()).filter_map(|row| match row.cell() {
            Some(OwnerCell::Took { by, .. }) => Some(by),
            _ => None,
        });
        Ok(Look {
            still,
            members: self.members(&takers.collect(), &staff, told, now)?,
            rests: BTreeMap::new(),
            staff,
            waits,
            questions,
            runs: self.runs.all()?.into_iter().map(|seen| seen.entry).collect(),
            now,
        })
    }

    /// Who idles for [`RESTS`] with no taken row to work on, by role: one whose rows all wait or are in open requests
    /// rests too, one at its plan's limit doesn't.
    fn rests(&self, look: &Look, open: &[Arc<Task>]) -> BTreeMap<String, BTreeSet<String>> {
        let rows = open.iter().filter(|task| task.paused.is_none()).flat_map(|task| {
            let rows = look.waits.rows(&task.id).iter().filter(|row| row.unfinished());
            rows.filter_map(move |row| Taken::of(look, task, row))
        });
        let busy: BTreeSet<&str> = rows.filter(|taken| !taken.held()).map(|taken| taken.by).collect();
        let long = |since: At| look.now.duration_since(since.into()) >= RESTS;
        let mut rests: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for member in &look.staff {
            if member.state == Presence::Idle
                && member.since.is_some_and(long)
                && !busy.contains(member.name.as_str())
                && !self.attendance.limited(member)
            {
                rests
                    .entry(member.role.clone())
                    .or_default()
                    .insert(member.name.clone());
            }
        }
        rests
    }

    /// When each of `takers` could not work: what the passes before found, and up to now for one that can't now.
    fn members(
        &self,
        takers: &BTreeSet<&str>,
        staff: &[StaffRow],
        told: &RowfreeTold,
        now: Timestamp,
    ) -> Result<BTreeMap<String, Still>, RowfreeError> {
        let mut members = told.still.clone();
        members.retain(|name, _| takers.contains(name.as_str()));
        for member in staff.iter().filter(|member| takers.contains(member.name.as_str())) {
            let stops = match member.state {
                Presence::Stuck => true,
                Presence::Idle => self.attendance.limited(member),
                // The rows of one that is off are free.
                Presence::Off | Presence::Working | Presence::Headless | Presence::Down => false,
            };
            if !stops {
                continue;
            }
            let still = members.entry(member.name.clone()).or_default();
            // One that the last pass found stopped as well was so all the while.
            let before = told.looked.filter(|looked| still.end() == Some(*looked));
            let since = member.since.map(Timestamp::from).into_iter().chain(before).min();
            still.add(since.unwrap_or(now), now);
        }
        Ok(members)
    }

    /// Whether the taker of `taken` still works on it, `asked` being what an earlier pass asked it. A clone that does
    /// not read is an error, and the row stays.
    fn find(&self, taken: &Taken<'_>, mut asked: Option<Asked>) -> Result<Found, Refusal> {
        let now = taken.look.now;
        let clones = Clones::of(&self.work, taken.by, &*self.runner);
        let take = taken.task.row_takes.get(taken.row.id());
        let repos = take.map_or(&[][..], |take| &take.repos);
        let over = |because: &str| {
            let worked = clones.worked(repos).unwrap_or_default();
            Ok(Found::Over(taken.left(because.to_owned(), &clones, &worked)))
        };
        let Some(taker) = taken.taker() else {
            return over("is no longer on the staff");
        };
        if taker.state == Presence::Off {
            return over("is set to off");
        }
        let ended = |asked: &&mut Asked| asked.answered.is_none() && !self.stands(taker, asked, now);
        if let Some(asked) = asked.as_mut().filter(ended) {
            asked.answered = Some(now);
        }
        let answered = asked.as_ref().and_then(|asked| asked.answered);
        let Some(seen) = taken
            .seen()
            .filter(|seen| taken.quiet(answered.map_or(*seen, |at| at.max(*seen))))
        else {
            return Ok(Found::Worked(asked));
        };
        let worked = clones.worked(repos)?;
        // A row that names no repository may leave its work in none.
        let written = match repos.is_empty() {
            true => clones.written()?,
            false => None,
        };
        let shown = worked.iter().map(|clone| clone.last).chain(written).chain(answered);
        let last = shown.fold(seen, Timestamp::max);
        if !taken.quiet(last) {
            return Ok(Found::Worked(asked));
        }
        match asked.filter(|asked| asked.answered.is_none()) {
            Some(asked) if taken.unanswered(&asked) => {
                let because = format!("shows no work on it since {} and did not answer", At::from(last));
                Ok(Found::Over(taken.left(because, &clones, &worked)))
            }
            Some(asked) => Ok(Found::Quiet(asked, None)),
            None => {
                let (id, row) = (&taken.task.id, taken.row.id());
                let rests = taken.rests();
                let end = rests.map_or("in a day".to_owned(), |name| {
                    format!("in an hour, since {name} has no row to work on")
                });
                let text = format!(
                    "{id} row `{row}`, which you took, shows no work since {}. Do you still work on it? Then say so with \
                     `{} msg taken` and this message's id. Without an answer it is free again {end}.",
                    At::from(last),
                    self.co.display()
                );
                let tell = Tell::owed(&taker.session, &text, Wake::Now);
                let asked = Asked {
                    by: taken.by.to_owned(),
                    at: now,
                    text,
                    answered: None,
                    wanted: rests.is_some(),
                };
                Ok(Found::Quiet(asked, Some(tell)))
            }
        }
    }

    /// Notes in `told` who of the takers stands at a question, and tells each lead of their rows of one that stood a day.
    fn stuck(&self, look: &Look, open: &[Arc<Task>], roster: &Roster, told: &mut RowfreeTold) -> Vec<Tell> {
        let mut before = mem::take(&mut told.stuck);
        let mut tells = Vec::new();
        for member in look.staff.iter().filter(|member| member.state == Presence::Stuck) {
            let mut rows: BTreeMap<&str, Vec<String>> = BTreeMap::new();
            for task in open {
                let taken = look.waits.rows(&task.id).iter().filter(|row| row.unfinished());
                let taken = taken.filter_map(|row| Taken::of(look, task, row));
                for taken in taken.filter(|taken| taken.by == member.name) {
                    let lead = task.standing_lead(roster).unwrap_or(MANAGER);
                    let row = format!("{} `{}`", task.id, taken.row.id());
                    rows.entry(lead).or_default().push(row);
                }
            }
            if rows.is_empty() {
                continue;
            }
            let same = before.remove(&member.name).filter(|was| was.since == member.since);
            let mut question = same.unwrap_or(AtQuestion {
                since: member.since,
                seen: look.now,
                told: false,
            });
            let from = question.since.map_or(question.seen, Timestamp::from);
            if !question.told && look.now.duration_since(from) >= QUIET {
                question.told = true;
                // A lead that stands there itself can't decide.
                tells.extend(rows.into_iter().map(|(lead, rows)| {
                    let to = if lead == member.session { MANAGER } else { lead };
                    let text = format!(
                        "**{} has stood at a question in its own window since {}** and can't go on until a person answers \
                         it there. It keeps what it took: {}. Leave it there, or give it to another with `{} plan`.",
                        member.name,
                        At::from(from),
                        rows.join(", "),
                        self.co.display()
                    );
                    Tell::ask(to, text, Wake::Now)
                }));
            }
            told.stuck.insert(member.name.clone(), question);
        }
        // While another session of a member runs a turn it is at work, and its question may stand on. One without a moment
        // can't be told from the next.
        before.retain(|name, was| was.since.is_some() && look.staff.iter().any(|member| member.name == *name));
        told.stuck.append(&mut before);
        tells
    }

    /// Whether `asked` stands open in the queue of `taker`.
    fn stands(&self, taker: &StaffRow, asked: &Asked, now: Timestamp) -> bool {
        self.sends.room.read(|mailroom| {
            let inbox = mailroom.inbox(&taker.session);
            inbox.queue(now.into()).any(|sent| sent.text == asked.text)
        })
    }

    /// The notices of `left`, a row of `task`.
    fn tells(&self, task: &Task, left: &Left, roster: &Roster, staff: &[StaffRow]) -> Vec<Tell> {
        let Left { name, row, done, .. } = left;
        let (id, why) = (&task.id, left.because.as_deref().unwrap_or_default());
        let known = match done.is_empty() {
            true => "Nothing is known of the work.".to_owned(),
            false => format!("What is known of the work: {done}."),
        };
        let lead = task.standing_lead(roster).unwrap_or(MANAGER);
        let text = format!("{id} row `{row}` is free again: {name} took it and {why}. {known}");
        let mut tells = vec![Tell::notice(lead, text, Wake::Ride)];
        // No message goes to one that is off.
        let here = |one: &&StaffRow| one.name == *name && one.session != lead && one.state != Presence::Off;
        if let Some(member) = staff.iter().find(here) {
            let text = format!(
                "{id} row `{row}`, which you took, is free again: {why}. If you go on with it, take it back: `{} take \
                 {id} {row}`. {known}",
                self.co.display()
            );
            tells.push(Tell::notice(&member.session, text, Wake::Now));
        }
        tells
    }
}

impl<A: Limits, B: TakesBack> Duty for Rowfree<A, B> {
    const NAME: &'static str = "rowfree";
    type Told = RowfreeTold;
    type Error = RowfreeError;

    fn every(&self, _: Timestamp) -> Duration {
        PACE
    }

    fn pass(&mut self, told: &mut RowfreeTold, now: Timestamp) -> Result<Vec<Tell>, RowfreeError> {
        let counts = |tasks: &[Arc<Task>]| -> BTreeMap<String, usize> {
            let open = tasks.iter().filter(|task| task.open());
            open.map(|task| (task.id.clone(), task.given_back().count())).collect()
        };
        let all = self.store.tasks()?.tasks;
        let heard = told.heard.take().unwrap_or_else(|| counts(&all));
        let open: Vec<Arc<Task>> = all.iter().filter(|task| task.open()).cloned().collect();
        let mut look = self.look(&open, &all, told, now)?;
        look.rests = self.rests(&look, &open);
        let mut before = mem::take(&mut told.asked);
        let mut tells = Vec::new();
        for task in open.iter().filter(|task| task.paused.is_none()) {
            let mut asked = before.remove(&task.id).unwrap_or_default();
            let rows = look.waits.rows(&task.id).iter().filter(|row| row.unfinished());
            for taken in rows
                .filter_map(|row| Taken::of(&look, task, row))
                .filter(|taken| !taken.held())
            {
                let row = taken.row.id();
                let was = match asked.get(row) {
                    Some(was) if was.by == taken.by => asked.remove(row),
                    _ => None,
                };
                let stays = |error: &Refusal| {
                    tracing::warn!(task = %task.id, row, %error, "rowfree: a row stays with its member");
                };
                let next = match self.find(&taken, was.clone()) {
                    Ok(Found::Worked(asked)) => Ok(asked.filter(|asked| asked.answered.is_some())),
                    Ok(Found::Quiet(asked, tell)) => {
                        tells.extend(tell);
                        Ok(Some(asked))
                    }
                    Ok(Found::Over(left)) => match task.id.parse() {
                        Ok(id) => self.gives.take_back(&id, taken.at(), left).map(|()| None),
                        Err(_) => Ok(None),
                    },
                    Err(error) => Err(error),
                };
                // Unread or unwritten, it is as the last pass left it.
                let next = next.inspect_err(stays).unwrap_or_else(|_| was.clone());
                match next {
                    Some(next) => {
                        told.asked
                            .entry(task.id.clone())
                            .or_default()
                            .insert(row.to_owned(), next);
                    }
                    None => was.iter().try_for_each(|was| self.sends.take_back(&was.text))?,
                }
            }
            before.insert(task.id.clone(), asked);
        }
        // What is left was asked about rows that are done, held, paused or somebody else's by now.
        for asked in before.values().flat_map(BTreeMap::values) {
            self.sends.take_back(&asked.text)?;
        }
        // From the log, so a pass that ended between a row's write and its notices tells of it the next time.
        let after = self.store.tasks()?.tasks;
        let roster = Roster::of(&*self.store)?;
        for task in after.iter().filter(|task| task.open()) {
            let from = heard.get(&task.id).copied().unwrap_or_default();
            for left in task.given_back().skip(from) {
                tells.extend(self.tells(task, left, &roster, &look.staff));
            }
        }
        tells.extend(self.stuck(&look, &open, &roster, told));
        told.heard = Some(counts(&after));
        told.looked = Some(now);
        told.still = look.members;
        Ok(tells)
    }
}
