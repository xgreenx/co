//! Tasks nobody may need any more. An open task that nothing moved for [`QUIET`] is asked about, unless it waits by its
//! nature, for the owner or for a day: its lead says that it is needed, and it rests for [`REST`]. Without an answer in
//! [`ANSWER`], or where the lead can't say, the owner is asked, for at most [`MOST`] tasks at a time.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use std::{fmt, fs, io};

use co_core::company::OWNER;
use co_core::details::Draft;
use co_core::{
    Body, IfThere as _, LastChange as _, MANAGER, Needed, Orbit, QuestionId, Refusal, Routing, TaskId, WATCHER,
};
use co_messages::messages::record::Wake;
use co_messages::msg::notices::{NoticeError, WatcherSends};
use co_messages::question::{About, Asking as Question};
use co_store::goal::Goal;
use co_store::raised::{Answer, TellsQuestions as _};
use co_store::roster::{EndedHold, Hold, Roster, RosterError, Session};
use co_store::store::{Store, StoreError, Writer};
use co_store::task::{LoadError, NoCarry, Task, TaskFile, Tasks as _, Telling};
use co_store::{Label, Need, Plan, What};
use co_usage::stamp::UtcDay as _;
use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::duty::{Duty, Tell};

/// How long an open task stays without a move before its lead is asked whether it is still needed. The hours of a stop
/// that held all of it don't count.
pub const QUIET: SignedDuration = SignedDuration::from_hours(5 * 24);
/// How long a task that is needed is not asked about again.
pub const REST: SignedDuration = SignedDuration::from_hours(14 * 24);
/// How long its lead has for the answer.
pub const ANSWER: SignedDuration = SignedDuration::from_hours(24);
/// The most tasks the owner is asked about at a time.
pub const MOST: usize = 3;
/// How often the tasks are read: nothing announces that none moved.
const EVERY: Duration = Duration::from_secs(60 * 60);
/// The most open rows a question names.
const NAMED: usize = 5;
/// The files of a task's folder that the program writes by itself.
const OWN: [&str; 3] = ["events.jsonl", "status.md", "decisions.md"];

/// The stops of all work: the one that stands and those that ended.
pub struct Stops<'r> {
    stands: Option<&'r Hold>,
    ended: &'r [EndedHold],
}

impl<'r> From<&'r Roster> for Stops<'r> {
    fn from(roster: &'r Roster) -> Stops<'r> {
        Stops {
            stands: roster.hold.as_ref(),
            ended: &roster.ended_holds,
        }
    }
}

impl Stops<'_> {
    /// Whether all of `task` stands still now.
    fn hold(&self, task: &str) -> bool {
        self.stands.is_some_and(|stop| stop.holds_all(task))
    }

    /// How long `task` could move between `last` and `now`.
    fn free(&self, task: &str, last: Timestamp, now: Timestamp) -> SignedDuration {
        let ended = self.ended.iter().filter(|stop| stop.holds_all(task));
        let ended = ended.map(|stop| (Timestamp::from(stop.began), Timestamp::from(stop.ended)));
        let stands = self.stands.filter(|stop| stop.holds_all(task));
        let stands = stands.map(|stop| (Timestamp::from(stop.at), now));
        ended
            .chain(stands)
            .fold(now.duration_since(last), |free, (began, over)| {
                let (began, over) = (began.max(last), over.min(now));
                free - over.duration_since(began).max(SignedDuration::ZERO)
            })
    }
}

/// A task as the question reads it: its log, its plan, and the last change of a file in its folder.
pub struct Kept<'t> {
    /// The task.
    pub task: &'t Task,
    /// Its plan.
    pub plan: &'t Plan,
    /// When a file in its folder that no program writes last changed, its threads' too; none where none tells.
    pub changed: Option<Timestamp>,
    /// Whether an item of the owner's list belongs to it.
    pub listed: bool,
}

/// Whether a task is asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asking {
    /// It moved within [`QUIET`].
    Moving {
        /// Its last move.
        last: Timestamp,
    },
    /// Nothing moved it for [`QUIET`]: its lead is asked.
    Due {
        /// Its last move.
        last: Timestamp,
        /// Whether its lead said since that they can't say.
        unsure: bool,
    },
    /// It is not asked about, however long it stands.
    Spared(Spared),
}

/// Why a task is not asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spared {
    /// It never ends by its nature.
    Standing,
    /// The owner paused it.
    Paused,
    /// The owner's stop holds all of it.
    Stopped,
    /// A question of it waits for the owner.
    Owner,
    /// It was moved to [`Orbit::Later`].
    Later,
    /// A row waits for this day, the nearest ahead: in its `after` cell or the reason it is held.
    Day(Date),
    /// Somebody said that it is needed; it rests until this day.
    Needed(Date),
}

impl fmt::Display for Spared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Spared::Standing => f.write_str("standing"),
            Spared::Paused => write!(f, "paused by {OWNER}"),
            Spared::Stopped => write!(f, "stopped by {OWNER}"),
            Spared::Owner => write!(f, "waits for {OWNER}"),
            Spared::Later => f.write_str("moved to later"),
            Spared::Day(day) => write!(f, "waits for {day}"),
            Spared::Needed(day) => write!(f, "needed, not asked about before {day}"),
        }
    }
}

impl Kept<'_> {
    /// When a file in `folder`, a task's, or in its `threads` last changed; none where it holds none.
    pub fn changed(folder: &Path) -> io::Result<Option<Timestamp>> {
        let mut last = None;
        for folder in [folder.to_owned(), folder.join("threads")] {
            for entry in fs::read_dir(&folder).if_there()?.into_iter().flatten() {
                let entry = entry?;
                if !OWN.iter().any(|own| entry.file_name() == *own) {
                    last = last.max(entry.metadata()?.changed());
                }
            }
        }
        Ok(last)
    }

    /// Whether its lead is asked at `now`, with `stops` left out of the time that it stands.
    pub fn asking(&self, stops: &Stops<'_>, now: Timestamp) -> Asking {
        let said = self.said();
        if stops.hold(&self.task.id) {
            return Asking::Spared(Spared::Stopped);
        }
        if let Some(spared) = self.spared(said, now) {
            return Asking::Spared(spared);
        }
        let last = self.logged().max(self.changed).unwrap_or(now);
        match stops.free(&self.task.id, last, now) >= QUIET {
            true => Asking::Due {
                last,
                unsure: said.is_some_and(|(at, needed)| at >= last && needed.because.is_none()),
            },
            false => Asking::Moving { last },
        }
    }

    /// The last event that a member or the owner wrote; that nobody can say whether it is needed moves nothing.
    fn logged(&self) -> Option<Timestamp> {
        let moves = |body: &Body| !matches!(body, Body::Needed(needed) if needed.because.is_none());
        let mut events = self.task.events.iter().rev();
        let last = events.find(|event| event.session != WATCHER && moves(&event.body))?;
        Some(last.at.into())
    }

    /// The last word on whether it is needed.
    fn said(&self) -> Option<(Timestamp, &Needed)> {
        self.task.events.iter().rev().find_map(|event| match &event.body {
            Body::Needed(needed) => Some((event.at.into(), &**needed)),
            _ => None,
        })
    }

    /// Why it is not asked about; none where nothing spares it.
    fn spared(&self, said: Option<(Timestamp, &Needed)>, now: Timestamp) -> Option<Spared> {
        let task = self.task;
        if task.standing {
            return Some(Spared::Standing);
        }
        if task.paused.is_some() {
            return Some(Spared::Paused);
        }
        if self.listed || task.owners_blockers().next().is_some() {
            return Some(Spared::Owner);
        }
        if task.moved.is_some_and(|place| place.orbit == Orbit::Later) {
            return Some(Spared::Later);
        }
        let needed = said.filter(|(at, needed)| needed.because.is_some() && now.duration_since(*at) < REST);
        if let Some((at, _)) = needed {
            return Some(Spared::Needed((at + REST).utc_day()));
        }
        self.waits_for(now.utc_day()).map(Spared::Day)
    }

    /// The nearest day after `today` that an unfinished row waits for, by its `after` cell or the reason it is held.
    fn waits_for(&self, today: Date) -> Option<Date> {
        let rows = self.plan.open_rows().into_iter();
        let days = rows.flat_map(|row| {
            let named = row.needs.iter().map(|need| need.what.clone());
            let held = row.on_hold().into_iter().flat_map(|reason| {
                let words = reason.split(|c: char| c.is_whitespace() || ",;()[]`*".contains(c));
                words
                    .map(|word| Need::of(word.trim_end_matches(['.', ':'])).what)
                    .collect::<Vec<_>>()
            });
            named.chain(held).collect::<Vec<_>>()
        });
        days.filter_map(|what| match what {
            What::Day(day) => Some(day),
            What::Row { .. }
            | What::Request(_)
            | What::Release(_)
            | What::Draft(_)
            | What::Run(_)
            | What::Question { .. } => None,
        })
        .filter(|day| *day > today)
        .min()
    }

    /// The question to the owner, for `id`, whose `intake` says what it is for; `last` moved it, and `unsure` says
    /// whether its lead can't say.
    fn question(&self, id: TaskId, intake: &str, last: Timestamp, unsure: bool) -> Question {
        let day = last.utc_day();
        let goal = Goal::of(intake).map(|goal| format!("What it is for: {} ", goal.sentence));
        // A lead that is down says nothing of the task, so silence recommends no end.
        let (lead, recommend, because) = match unsure {
            true => (
                "Its lead can't say whether we need it.",
                "no",
                "Nobody who leads it says that it is needed.",
            ),
            false => (
                "Its lead gave no answer in a day.",
                "yes",
                "Its lead did not answer, and going on closes nothing.",
            ),
        };
        let rows = self.plan.open_rows();
        let names: Vec<String> = rows
            .iter()
            .take(NAMED)
            .map(|row| Label::from(&*row.label).name)
            .collect();
        let left = match rows.len() {
            0 => "No open piece is left in its plan.".to_owned(),
            all if all > NAMED => format!("Left: {}, and {} more.", names.join(", "), all - NAMED),
            _ => format!("Left: {}.", names.join(", ")),
        };
        Question {
            what: format!("Do we still need {id}, {}?", self.task.title),
            why: format!(
                "{}Nothing moved it since {day}. {lead} {left}",
                goal.unwrap_or_default()
            ),
            choices: ["yes: it goes on", "no: its manager closes it"]
                .map(|choice| choice.parse())
                .into_iter()
                .flatten()
                .collect(),
            recommend: recommend.parse().ok(),
            because: Some(because.to_owned()),
            topic: None,
            kept_by: None,
            needs: Vec::new(),
            told: Vec::new(),
            owner: Some(Box::new(Draft {
                step: Some(format!("Nothing moved it since {day}.")),
                by: Some("no hurry: it rests until the answer".to_owned()),
                undo: Some("A closed task is opened anew by a word.".to_owned()),
                ..Draft::default()
            })),
            unlike: Vec::new(),
            blocks: true,
            about: About { task: id, row: None },
        }
    }
}

/// What the daemon does for the duty.
pub trait Owner: Send + 'static {
    /// The tasks that are never named to the owner by a program.
    fn hidden(&self) -> Result<BTreeSet<String>, Refusal>;

    /// Puts `question` on the owner's list, about the whole of its task.
    fn ask(&self, question: Question) -> Result<QuestionId, Refusal>;
}

/// The duty: one pass an hour over the open tasks.
pub struct StillNeeded<O> {
    /// The tasks, their plans and the roster.
    pub store: Arc<Store>,
    /// The log with the questions, and what takes an ask back.
    pub sends: WatcherSends,
    /// Whom each role escalates to, for the log's writer.
    pub routing: Routing,
    /// Who asks the owner.
    pub owner: O,
}

/// What the duty keeps between passes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StillNeededTold {
    /// The asks to the leads, by task, while the task is due.
    #[serde(default)]
    asked: BTreeMap<String, Asked>,
    /// The open questions to the owner, by task.
    #[serde(default)]
    put: BTreeMap<String, QuestionId>,
    /// When the owner's answer to one that is no yes came, by task: its manager has [`REST`] to close it.
    #[serde(default)]
    ended: BTreeMap<String, Timestamp>,
    /// The hidden tasks that nobody vouched for and the managers heard of.
    #[serde(default)]
    handed: BTreeSet<String>,
}

/// An ask to a task's lead.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Asked {
    at: Timestamp,
    text: String,
}

/// Why a pass told nothing.
#[derive(Debug, Error)]
pub enum StillNeededError {
    /// The tasks or a plan did not read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The task did not take the answer.
    #[error(transparent)]
    Load(#[from] LoadError),
    /// The roster did not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// A task's folder did not read.
    #[error("a task's folder did not read: {0}")]
    Folder(#[from] io::Error),
    /// The questions or the hidden tasks did not read.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// An ask was not taken back.
    #[error(transparent)]
    Taking(#[from] NoticeError),
}

/// A task whose lead vouches for nothing.
struct Doubted<'t> {
    kept: Kept<'t>,
    plan_of: TaskId,
    last: Timestamp,
    unsure: bool,
}

impl<O: Owner> StillNeeded<O> {
    /// Moves on what the owner answered since the last pass: a yes is written to the task's log.
    fn answered(&self, told: &mut StillNeededTold, now: Timestamp) -> Result<(), StillNeededError> {
        for (task, question) in told.put.clone() {
            let open = self
                .sends
                .room
                .read(|mailroom| mailroom.questions().get(question).is_some());
            if open {
                continue;
            }
            let id: Vec<TaskId> = task.parse().into_iter().collect();
            let questions = self.sends.room.of(&id)?;
            let words = questions.answer(&question).and_then(Answer::words);
            if words.is_some_and(|words| words.starts_with("yes")) {
                let session = Session {
                    id: WATCHER.to_owned(),
                    claude: None,
                };
                let writer = Writer {
                    session: &session,
                    routing: &self.routing,
                    carry: &mut NoCarry,
                };
                let because = Some(format!("{OWNER} answered {question}"));
                let needed = |_: &Task| Ok::<_, StillNeededError>(Needed { because }.into());
                self.store.append(&task, needed, writer, None)?;
            } else {
                told.ended.insert(task.clone(), now);
            }
            told.put.remove(&task);
        }
        told.ended.retain(|_, at| now.duration_since(*at) < REST);
        Ok(())
    }

    /// Whom the ask about `task` goes to, and what it says.
    fn ask(task: &Task, roster: &Roster, last: Timestamp) -> (String, String) {
        let id = &task.id;
        let lead = task.standing_lead(roster).unwrap_or(MANAGER).to_owned();
        let text = format!(
            "Is {id} still needed? Nothing moved it since {}.\n- It is: `co task needed {id} --because \"<{OWNER}'s words, or \
             the open row that asks for it>\"`.\n- You can't say: `co task needed {id} --unsure`, and {OWNER} is asked.\n- It \
             is not: its {MANAGER} closes it.\nWithout an answer in a day {OWNER} is asked.",
            last.utc_day()
        );
        (lead, text)
    }

    /// Asks the owner about the first of `doubted` that nobody was asked about, as many as [`MOST`] allows.
    fn put(&self, mut doubted: Vec<Doubted<'_>>, told: &mut StillNeededTold) -> Result<Vec<Tell>, StillNeededError> {
        if doubted.is_empty() {
            return Ok(Vec::new());
        }
        doubted.sort_by_key(|one| one.last);
        let hidden = self.owner.hidden()?;
        let mut tells = Vec::new();
        for Doubted {
            kept,
            plan_of,
            last,
            unsure,
        } in doubted
        {
            let task = kept.task;
            if hidden.contains(&task.id) || task.telling == Some(Telling::KeptBack) {
                if told.handed.insert(task.id.clone()) {
                    let text = format!(
                        "Nobody says whether {} is still needed, and nothing moved it since {}. It is kept back, so no \
                         program asks {OWNER}: ask them yourself, or say `co task needed {} --because \"<why>\"`.",
                        task.id,
                        last.utc_day(),
                        task.id
                    );
                    tells.push(Tell::ask(MANAGER, text, Wake::Now));
                }
                continue;
            }
            if told.put.len() >= MOST {
                continue;
            }
            let intake = self.store.text(&task.id, TaskFile::Intake)?;
            match self.owner.ask(kept.question(plan_of, &intake, last, unsure)) {
                Ok(question) => {
                    told.put.insert(task.id.clone(), question);
                }
                Err(error) => {
                    tracing::warn!(task = %task.id, %error, "co_watch::stillneeded: the owner was not asked");
                }
            }
        }
        Ok(tells)
    }
}

impl<O: Owner> Duty for StillNeeded<O> {
    const NAME: &'static str = "still-needed";
    type Told = StillNeededTold;
    type Error = StillNeededError;

    fn every(&self, _: Timestamp) -> Duration {
        EVERY
    }

    fn pass(&mut self, told: &mut StillNeededTold, now: Timestamp) -> Result<Vec<Tell>, StillNeededError> {
        self.answered(told, now)?;
        let roster = Roster::of(&*self.store)?;
        let stops = Stops::from(&roster);
        let listed: BTreeSet<String> = self.sends.room.read(|mailroom| {
            let details = mailroom.awaited_items().filter_map(|item| item.details.as_ref());
            details
                .filter_map(|details| Some(details.task.as_ref()?.to_string()))
                .collect()
        });
        let tasks = self.store.tasks()?.tasks;
        let mut plans = Vec::new();
        for task in tasks.iter().filter(|task| task.open()) {
            plans.push((task, Plan::from(self.store.text(&task.id, TaskFile::Plan)?.as_str())));
        }
        let with_owner =
            |task: &String| listed.contains(task) || told.put.contains_key(task) || told.ended.contains_key(task);
        let listed: BTreeSet<&String> = tasks
            .iter()
            .map(|task| &task.id)
            .filter(|task| with_owner(task))
            .collect();
        let (mut tells, mut doubted) = (Vec::new(), Vec::new());
        // The tasks whose lead's ask may stand, and those whose lead said that they can't say.
        let (mut due, mut unsaid) = (BTreeSet::new(), BTreeSet::new());
        for (task, plan) in &plans {
            let kept = Kept {
                task,
                plan,
                changed: Kept::changed(&self.store.root().join(&task.id))?,
                listed: listed.contains(&task.id),
            };
            let (last, unsure) = match kept.asking(&stops, now) {
                Asking::Due { last, unsure } => (last, unsure),
                // Its lead's ask waits on with the task.
                Asking::Spared(Spared::Stopped) => {
                    due.insert(task.id.clone());
                    continue;
                }
                Asking::Moving { .. } | Asking::Spared(_) => continue,
            };
            let Ok(plan_of) = task.id.parse() else {
                continue;
            };
            due.insert(task.id.clone());
            if unsure {
                unsaid.insert(task.id.clone());
            }
            let late = |asked: &Asked| stops.free(&task.id, asked.at, now) >= ANSWER;
            if unsure || told.asked.get(&task.id).is_some_and(late) {
                doubted.push(Doubted {
                    kept,
                    plan_of,
                    last,
                    unsure,
                });
            } else if !told.asked.contains_key(&task.id) {
                let (lead, text) = Self::ask(task, &roster, last);
                tells.push(Tell::owed(lead, &text, Wake::Now));
                told.asked.insert(task.id.clone(), Asked { at: now, text });
            }
        }
        told.handed.retain(|task| due.contains(task));
        tells.extend(self.put(doubted, told)?);
        let over: Vec<String> = told
            .asked
            .keys()
            .filter(|task| !due.contains(*task) || unsaid.contains(*task) || told.put.contains_key(*task))
            .cloned()
            .collect();
        for task in over {
            if let Some(asked) = told.asked.remove(&task) {
                self.sends.take_back(&asked.text)?;
            }
        }
        Ok(tells)
    }
}
