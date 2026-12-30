//! The rows their member works on no more. One whose member left the staff or is set to off is free again at once. Where
//! nothing shows work on a row for 4 hours, its member is asked, and the row is free again once the question stood open
//! for one. Only hours in which the member could work count: none in which nobody did, the owner held all work, or the
//! member was at its plan's limit, put to rest or stuck at a question in its window. One at rest is asked nothing. One
//! that stood at a question there for a day by the clock keeps its rows, and the leads of their tasks hear it. The log
//! says what `co` knows of the work, the member and the task's lead hear it, and the duty over the rows that wait no more
//! offers it.

mod clones;
mod still;

use std::{
    cell::RefCell,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    mem,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    Body,
    CommandRunner,
    CompanyRoles,
    Event,
    Home,
    Left,
    MANAGER,
    Presence,
    Refusal,
    StaffRow,
    Stored,
    TaskId,
    WATCHER,
};
use co_messages::{
    messages::{
        mailroom::Mailroom,
        record::Wake,
    },
    msg::notices::WatcherSends,
};
use co_run::{
    Entry,
    Runs,
};
use co_store::{
    OwnerCell,
    Row,
    Waits,
    action::Action,
    order::Subtask,
    raised::{
        Stands,
        TaskQuestions,
        TellsQuestions as _,
    },
    roster::{
        Absent,
        EndedHold,
        Hold,
    },
    store::ReadStore,
    task::{
        Of,
        Task,
        Tasks as _,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    attendance::Attendance,
    duty::{
        Duty,
        PassError,
        Tell,
        To,
    },
    rowfree::{
        clones::{
            Clones,
            Worked,
        },
        still::Still,
    },
};

/// How long a member could work and nothing shows work on its row until it is asked.
const QUIET: SignedDuration = SignedDuration::from_hours(4);
/// How long it could answer until the row is free again.
const ANSWER: SignedDuration = SignedDuration::from_hours(1);
/// How long a member stands at a question in its window until the leads hear it.
const STUCK: SignedDuration = SignedDuration::from_hours(24);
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
    fn take_back(
        &self,
        task: &TaskId,
        taken: Option<At>,
        left: Left,
    ) -> Result<(), Refusal>;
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
    /// The home that the checkouts of local projects stand below.
    pub home: Home,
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

/// What a pass reads once for all rows.
struct Look {
    staff: Vec<StaffRow>,
    questions: TaskQuestions,
    waits: Waits,
    runs: RefCell<LastRuns>,
    /// When nobody worked.
    still: Still,
    /// The owner's hold, while it stands.
    hold: Option<Hold>,
    /// The holds that were lifted.
    ended_holds: Vec<EndedHold>,
    /// When each member with a taken row could not work, by its name.
    members: BTreeMap<String, Still>,
    /// The members put to rest, by name, each since when.
    rests: BTreeMap<String, Timestamp>,
    now: Timestamp,
}

/// The queue's runs, read from the newest back only as far as a row asks.
struct LastRuns {
    /// Those read, the newest first.
    read: Vec<Entry>,
    /// The older ones.
    older: Box<dyn Iterator<Item = Entry>>,
}

impl LastRuns {
    /// The last run that `is` picks among those added at `since` or later.
    fn find(&mut self, since: At, is: impl Fn(&Entry) -> bool) -> Option<Entry> {
        let mut nth = 0;
        loop {
            if nth == self.read.len() {
                self.read.extend(self.older.next());
            }
            let run = self.read.get(nth).filter(|run| run.added >= since)?;
            if is(run) {
                return Some(run.clone());
            }
            nth += 1;
        }
    }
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
        let mut still = look.still.and(look.members.get(by));
        for ended in look
            .ended_holds
            .iter()
            .filter(|ended| ended.stops(task, row))
        {
            still.add(ended.began.into(), ended.ended.into());
        }
        Some(Taken {
            look,
            task,
            row,
            by,
            session: named.map(|(session, _)| session.as_str()),
            still,
        })
    }

    /// Whether something holds the row with its taker: the owner's hold, what it waits for, an open request,
    /// merged ones that wait to be seen live, or a question of its taker that nobody has answered. A request of the taker
    /// that names no row may be for this one.
    fn held(&self) -> bool {
        let Taken {
            look,
            task,
            row,
            session,
            ..
        } = self;
        let request = task.open_requests_of(row.id(), Of::Work).next().is_some()
            || task
                .unsettled_pr_links()
                .any(|(pr, by)| task.names_no_row(pr) && Some(by) == *session);
        let asks = |stands: &Stands| matches!(stands, Stands::Open { asker, .. } if Some(asker.as_str()) == *session);
        look.hold.as_ref().is_some_and(|hold| hold.stops(task, row))
            || request
            || task.merged_rows(None).contains_key(row.id())
            || look.waits.wait(&task.id, row).is_some()
            || look
                .questions
                .asked(&task.id)
                .any(|raised| asks(&raised.stands))
    }

    /// The taker on the staff; none once it left.
    fn taker(&self) -> Option<&'l StaffRow> {
        let known = |one: &&StaffRow| {
            one.name == self.by || Some(one.session.as_str()) == self.session
        };
        self.look.staff.iter().find(known)
    }

    /// When the take was written; none for one that the log does not tell of.
    fn at(&self) -> Option<At> {
        self.task.row_takes.get(self.row.id()).map(|take| take.at)
    }

    /// The taker's last step in the task.
    fn step(&self) -> Option<&'l Event> {
        let own =
            |event: &&Event| Some(self.task.member_id(&event.session)) == self.session;
        self.task.events.iter().map(Arc::as_ref).rfind(own)
    }

    /// The last run the taker asked for with the task since the take; none where the take is not known.
    fn run(&self) -> Option<Entry> {
        let own = |run: &Entry| {
            let of = run.what.task.as_ref().map(ToString::to_string);
            run.what.owner == self.by
                && run.what.is_awaited()
                && of.as_deref() == Some(&self.task.id)
        };
        self.look.runs.borrow_mut().find(self.at()?, own)
    }

    /// When the store last saw the taker at work on the task; none where the take is not known.
    fn stepped(&self) -> Option<Timestamp> {
        let step = self.step().map(|step| step.at);
        step.into_iter()
            .chain([self.at()?])
            .max()
            .map(Timestamp::from)
    }

    /// When the queue last did.
    fn ran(&self) -> Option<Timestamp> {
        self.run().map(|run| run.ended.unwrap_or(run.added).into())
    }

    /// Whether the taker could work for [`QUIET`] since `last`.
    fn quiet(&self, last: Timestamp) -> bool {
        self.still.outside(last, self.look.now) >= QUIET
    }

    /// Whether the taker had the time to answer that it was told.
    fn unanswered(&self, asked: &Asked) -> bool {
        self.still.outside(asked.at, self.look.now) >= ANSWER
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
            let end = run
                .end
                .as_ref()
                .map_or("not ended".to_owned(), ToString::to_string);
            done.push(format!("run {} of `{}`: {end}", run.id, run.what.said()));
        }
        if let Some(step) = self
            .step()
            .filter(|step| !matches!(step.body, Body::Taken(_)))
        {
            done.push(format!(
                "last step in the task: {} at {}",
                step.body.kind(),
                step.at
            ));
        }
        Left {
            name: self.by.to_owned(),
            row: self.row.id().to_owned(),
            waits: Vec::new(),
            branch: place.and_then(|place| place.pushed.ok().flatten()),
            done: done.join("; "),
            left: String::new(),
            tried: String::new(),
            known: String::new(),
            changes: String::new(),
            because: Some(because),
            back: None,
            handed_on: Stored::default(),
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
            // One that went with a sent-back request is told by who sent it on.
            Body::Left(left) if left.because.is_some() && left.handed_on.is_empty() => {
                Some(&**left)
            }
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
    ) -> Result<Look, PassError> {
        let ids: Vec<TaskId> = open
            .iter()
            .filter_map(|task| task.id.parse().ok())
            .collect();
        let questions = self.sends.room.of(&ids)?;
        let steps = all.iter().flat_map(|task| &task.events);
        let steps = steps
            .filter(|step| step.session != WATCHER)
            .map(|step| step.at.into());
        let still = Still::between(steps, now);
        let roster = self.store.roster()?;
        let staff = self.attendance.rows()?;
        let waits = Waits::of(all, |id| self.store.plan(id), &questions)?;
        let rows = open.iter().flat_map(|task| waits.rows(&task.id));
        let takers = rows
            .filter(|row| row.open())
            .filter_map(|row| match row.cell() {
                Some(OwnerCell::Took { by, .. }) => Some(by),
                _ => None,
            });
        let rests: BTreeMap<String, Timestamp> = staff
            .iter()
            .filter_map(|member| {
                let rest = roster.rest_of(&member.name)?;
                Some((member.name.clone(), rest.at.into()))
            })
            .collect();
        Ok(Look {
            still,
            hold: roster.hold.clone(),
            ended_holds: roster.ended_holds.clone(),
            members: self.members(&takers.collect(), (&staff, &rests), told, now)?,
            rests,
            staff,
            waits,
            questions,
            runs: RefCell::new(LastRuns {
                read: Vec::new(),
                older: Box::new(self.runs.newest()?),
            }),
            now,
        })
    }

    /// When each of `takers` could not work: what the passes before found, and up to now for one that can't now.
    fn members(
        &self,
        takers: &BTreeSet<&str>,
        (staff, rests): (&[StaffRow], &BTreeMap<String, Timestamp>),
        told: &RowfreeTold,
        now: Timestamp,
    ) -> Result<BTreeMap<String, Still>, PassError> {
        let mut members = told.still.clone();
        members.retain(|name, _| takers.contains(name.as_str()));
        for member in staff
            .iter()
            .filter(|member| takers.contains(member.name.as_str()))
        {
            if let Some(since) = rests.get(&member.name) {
                let still = members.entry(member.name.clone()).or_default();
                still.add(*since, now);
            }
            let stops = match member.state {
                Presence::Stuck => true,
                Presence::Idle => self.attendance.limited(member),
                // The rows of one that is off are free.
                Presence::Off
                | Presence::Working
                | Presence::Headless
                | Presence::Down => false,
            };
            if !stops {
                continue;
            }
            let still = members.entry(member.name.clone()).or_default();
            // One that the last pass found stopped as well was so all the while.
            let before = told.looked.filter(|looked| still.end() == Some(*looked));
            let since = member
                .since
                .map(Timestamp::from)
                .into_iter()
                .chain(before)
                .min();
            still.add(since.unwrap_or(now), now);
        }
        Ok(members)
    }

    /// Whether the taker of `taken` still works on it, `asked` being what an earlier pass asked it. A clone that does
    /// not read is an error, and the row stays.
    fn find(
        &self,
        taken: &Taken<'_>,
        mut asked: Option<Asked>,
    ) -> Result<Found, Refusal> {
        let now = taken.look.now;
        let clones = Clones::of(&self.work, taken.by, &self.home, &*self.runner);
        let take = taken.task.row_takes.get(taken.row.id());
        let repos = take.map_or(&[][..], |take| &take.repos);
        let over = |because: &str| {
            let worked = clones.worked(repos).unwrap_or_default();
            Ok(Found::Over(taken.left(
                because.to_owned(),
                &clones,
                &worked,
            )))
        };
        let Some(taker) = taken.taker() else {
            return over("is no longer on the staff");
        };
        if taker.state == Presence::Off {
            return over("is set to off");
        }
        if taken.look.rests.contains_key(&taker.name) {
            // What it was asked before is taken back.
            return Ok(Found::Worked(asked));
        }
        let ended = |asked: &&mut Asked| asked.answered.is_none() && !self.stands(asked);
        if let Some(asked) = asked.as_mut().filter(ended) {
            asked.answered = Some(now);
        }
        let answered = asked.as_ref().and_then(|asked| asked.answered);
        let quiet =
            |seen: &Timestamp| taken.quiet(answered.map_or(*seen, |at| at.max(*seen)));
        // The queue is read for a row alone that the store knows no work on.
        let stepped = taken.stepped().filter(quiet);
        let Some(seen) = stepped
            .map(|seen| seen.max(taken.ran().unwrap_or(seen)))
            .filter(quiet)
        else {
            return Ok(Found::Worked(asked));
        };
        let worked = clones.worked(repos)?;
        // A row that names no repository may leave its work in none.
        let written = match repos.is_empty() {
            true => clones.written()?,
            false => None,
        };
        let shown = worked
            .iter()
            .map(|clone| clone.last)
            .chain(written)
            .chain(answered);
        let last = shown.fold(seen, Timestamp::max);
        if !taken.quiet(last) {
            return Ok(Found::Worked(asked));
        }
        match asked.filter(|asked| asked.answered.is_none()) {
            Some(asked) if taken.unanswered(&asked) => {
                let because = format!(
                    "shows no work on it since {} and did not answer",
                    At::from(last)
                );
                Ok(Found::Over(taken.left(because, &clones, &worked)))
            }
            Some(asked) => Ok(Found::Quiet(asked, None)),
            None => {
                let (id, row) = (&taken.task.id, taken.row.id());
                let text = format!(
                    "{id} row `{row}`, which {} took, shows no work since {}. Does its work go on? Then say so with \
                     `{} msg taken` and this message's id. Without an answer it is free again in an hour.",
                    taker.name,
                    At::from(last),
                    self.co.display()
                );
                // Its silence frees the row, so its lead is asked while the taker works on something else.
                let to = match id.parse() {
                    Ok(task) => To::soon(
                        &taker.session,
                        [Subtask {
                            task,
                            row: row.to_owned(),
                        }],
                    ),
                    Err(_) => To::from(&taker.session),
                };
                let tell = Tell::owed(to, &text, Wake::Now);
                let asked = Asked {
                    by: taken.by.to_owned(),
                    at: now,
                    text,
                    answered: None,
                };
                Ok(Found::Quiet(asked, Some(tell)))
            }
        }
    }

    /// Notes in `told` who of the takers stands at a question, and tells each lead of their rows of one that stood a day.
    fn stuck(
        &self,
        look: &Look,
        open: &[Arc<Task>],
        gone: &Absent,
        told: &mut RowfreeTold,
    ) -> Vec<Tell> {
        let mut before = mem::take(&mut told.stuck);
        let mut tells = Vec::new();
        for member in look
            .staff
            .iter()
            .filter(|member| member.state == Presence::Stuck)
        {
            let mut rows: BTreeMap<&str, Vec<String>> = BTreeMap::new();
            for task in open {
                let taken = look.waits.rows(&task.id).iter().filter(|row| row.open());
                let taken = taken.filter_map(|row| Taken::of(look, task, row));
                for taken in taken.filter(|taken| taken.by == member.name) {
                    let lead = task.lead(gone).unwrap_or(MANAGER);
                    let row = format!("{} `{}`", task.id, taken.row.id());
                    rows.entry(lead).or_default().push(row);
                }
            }
            if rows.is_empty() {
                continue;
            }
            let same = before
                .remove(&member.name)
                .filter(|was| was.since == member.since);
            let mut question = same.unwrap_or(AtQuestion {
                since: member.since,
                seen: look.now,
                told: false,
            });
            let from = question.since.map_or(question.seen, Timestamp::from);
            if !question.told && look.now.duration_since(from) >= STUCK {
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
                    Tell::act(to, text, Wake::Now)
                }));
            }
            told.stuck.insert(member.name.clone(), question);
        }
        // While another session of a member runs a turn it is at work, and its question may stand on. One without a moment
        // can't be told from the next.
        before.retain(|name, was| {
            was.since.is_some() && look.staff.iter().any(|member| member.name == *name)
        });
        told.stuck.append(&mut before);
        tells
    }

    /// Whether `asked` stands open, at its row or with a lead.
    fn stands(&self, asked: &Asked) -> bool {
        let open = |mailroom: &Mailroom| mailroom.is_asked(&asked.text);
        self.sends.room.read(open)
    }

    /// The notices of `left`, a row of `task`.
    fn tells(
        &self,
        task: &Task,
        left: &Left,
        gone: &Absent,
        staff: &[StaffRow],
    ) -> Vec<Tell> {
        let Left {
            name, row, done, ..
        } = left;
        let (id, why) = (&task.id, left.because.as_deref().unwrap_or_default());
        let known = match done.is_empty() {
            true => "Nothing is known of the work.".to_owned(),
            false => format!("What is known of the work: {done}."),
        };
        let lead = task.lead(gone).unwrap_or(MANAGER);
        let text =
            format!("{id} row `{row}` is free again: {name} took it and {why}. {known}");
        let mut tells = vec![Tell::notice(lead, text, Wake::Ride)];
        // No message goes to one that is off.
        let here = |one: &&StaffRow| {
            one.name == *name && one.session != lead && one.state != Presence::Off
        };
        if let Some(member) = staff.iter().find(here) {
            let text = format!(
                "{id} row `{row}`, which {name} took, is free again: {why}. Whoever goes on with it takes it: `{} take \
                 {id} {row}`. {known}",
                self.co.display()
            );
            // It lies at the row, though that is no longer theirs: whoever takes it reads there what is known of the work.
            let to = match id.parse() {
                Ok(task) => {
                    let row = Subtask {
                        task,
                        row: row.clone(),
                    };
                    let role = CompanyRoles::position_of(&member.role);
                    To::action(&member.session, Action::work(role, row))
                }
                Err(_) => To::from(&member.session),
            };
            tells.push(Tell::notice(to, text, Wake::Now));
        }
        tells
    }
}

impl<A: Limits, B: TakesBack> Duty for Rowfree<A, B> {
    const NAME: &'static str = "rowfree";
    const EVERY: Duration = PACE;
    type Told = RowfreeTold;
    type Error = PassError;

    fn pass(
        &mut self,
        told: &mut RowfreeTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let counts = |tasks: &[Arc<Task>]| -> BTreeMap<String, usize> {
            let open = tasks.iter().filter(|task| task.open());
            open.map(|task| (task.id.clone(), task.given_back().count()))
                .collect()
        };
        let all = self.store.tasks()?.tasks;
        let heard = told.heard.take().unwrap_or_else(|| counts(&all));
        let open: Vec<Arc<Task>> =
            all.iter().filter(|task| task.open()).cloned().collect();
        let look = self.look(&open, &all, told, now)?;
        let mut before = mem::take(&mut told.asked);
        let mut tells = Vec::new();
        let mut took_back = BTreeSet::new();
        for task in open.iter().filter(|task| task.paused.is_none()) {
            let mut asked = before.remove(&task.id).unwrap_or_default();
            let rows = look.waits.rows(&task.id).iter().filter(|row| row.open());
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
                    Ok(Found::Worked(asked)) => {
                        Ok(asked.filter(|asked| asked.answered.is_some()))
                    }
                    Ok(Found::Quiet(asked, tell)) => {
                        tells.extend(tell);
                        Ok(Some(asked))
                    }
                    Ok(Found::Over(left)) => match task.id.parse() {
                        Ok(id) => {
                            took_back.insert(task.id.clone());
                            self.gives.take_back(&id, taken.at(), left).map(|()| None)
                        }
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
                    None => was
                        .iter()
                        .try_for_each(|was| self.sends.take_back(&was.text))?,
                }
            }
            before.insert(task.id.clone(), asked);
        }
        // What is left was asked about rows that are done, held, paused or somebody else's by now.
        for asked in before.values().flat_map(BTreeMap::values) {
            self.sends.take_back(&asked.text)?;
        }
        // From the log, so a pass that ended between a row's write and its notices tells of it the next time.
        let mut after = all;
        for task in &mut after {
            if took_back.contains(&task.id) {
                *task = Arc::new(self.store.load(&task.id)?);
            }
        }
        let gone = self.store.roster()?.gone(&self.sends.settings.now().limits);
        for task in after.iter().filter(|task| task.open()) {
            let from = heard.get(&task.id).copied().unwrap_or_default();
            for left in task.given_back().skip(from) {
                tells.extend(self.tells(task, left, &gone, &look.staff));
            }
        }
        tells.extend(self.stuck(&look, &open, &gone, told));
        told.heard = Some(counts(&after));
        told.looked = Some(now);
        told.still = look.members;
        Ok(tells)
    }
}
