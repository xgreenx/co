//! The last looks: a row whose requests are all merged leaves its builder, and somebody else looks whether it works.
//!
//! Each pass compares the merged rows with the looks in the tasks' logs and opens each that is missing, so a merge that
//! nobody heard of has its look too. Where steps that build something are open, the builder is asked once whether more is
//! to come; no answer in ten minutes is a no. A look is ripe while the program that serves holds each merge of co's code,
//! and at once for any other code. A ripe one is offered to the members at rest, release operators and assistants first
//! and never its builder, and then told each hour: to whoever has it, else to the next one at rest. Nobody hears of a look
//! that is not ripe, of a row that the owner's stop or a person holds, and before the day that a member set for a later look.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    io,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    DEVELOPER,
    LookOpened,
    PullRequestRef,
    RELEASE_OPERATOR,
    Refusal,
    TaskId,
    company::PROGRAM_REPOSITORY,
};
use co_github::{
    Answers,
    GitHub,
    GitHubError,
};
use co_ledger::Reminders;
use co_messages::{
    members::KeptStaff,
    messages::record::Wake,
    msg::notices::WatcherSends,
};
use co_store::{
    Row,
    order::Subtask,
    roster::Member,
    stamp::UtcDay as _,
    steps::RowSteps,
    store::ReadStore,
    task::{
        LastLook,
        Looker,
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
    duty::{
        Duty,
        News,
        PassError,
        STORE_REST,
        Tell,
        news::CountNews,
    },
    program::Program,
};

/// How the question to a row's builder begins; its row and task follow, then ` is merged`.
pub const ASKS_OF_A_ROW: &str = "Each request linked for your row ";
/// How the offer of a look begins; its row and task follow, then `.**`.
pub const LOOK_IS_FREE: &str = "**A last look is free: ";
/// How often the rows are read with no change of a task, at least: a plan that did not read is read again.
const EVERY: Duration = Duration::from_secs(60 * 60);
/// How long the builder has to say that more is to come.
const ANSWER: SignedDuration = SignedDuration::from_mins(10);
/// How long the word of a builder that more is to come stands with no further merge.
const LATER: SignedDuration = SignedDuration::from_hours(24);
/// How long the release operators and assistants alone know of a look.
const FIRST: SignedDuration = SignedDuration::from_mins(3);
/// How long after a word about a look the next one comes.
const AGAIN: SignedDuration = SignedDuration::from_hours(1);
/// The role that helps the manager.
const ASSISTANT: &str = "assistant";

/// Writes the looks into the tasks' logs, and tells who is at rest.
pub trait Looks: Send + 'static {
    /// Opens the look at a row of `task`, unless its log has it.
    fn open(&self, task: &TaskId, opened: LookOpened) -> Result<(), Refusal>;

    /// Ends the look at `row` of `task`, which works by what was `seen`.
    fn close(&self, task: &TaskId, row: &str, seen: String) -> Result<(), Refusal>;

    /// The members of the staff that have nothing to do now.
    fn at_rest(&self) -> Result<Vec<Member>, Refusal>;
}

/// The duty: one pass at each change of a task.
pub struct LastMerge<G, L> {
    /// The staff, whose tasks the pass reads.
    staff: Arc<KeptStaff>,
    /// The store, whose plans it reads.
    store: Arc<ReadStore>,
    /// Takes an ask back.
    sends: WatcherSends,
    /// Tells each merge's commit.
    github: Arc<G>,
    /// Tells whether the program that serves holds a commit; none where it knows no commit of its own.
    program: Option<Arc<dyn Program>>,
    /// Writes the looks.
    looks: L,
    /// Whether the program holds each merge of co's code that a pass found the commit of: the program does not change
    /// while it runs, nor does a merge's commit. One that knows no commit of its own is taken to hold each.
    holds: HashMap<PullRequestRef, bool>,
    /// When the last pass has something to do again.
    due: Option<Timestamp>,
}

/// What was said of the merged rows, by task and row.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LastMergeTold(BTreeMap<String, BTreeMap<String, Said>>);

/// What was said of one row.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Said {
    /// The merged requests it was about.
    merged: BTreeSet<PullRequestRef>,
    /// The ask that stands open: to the builder, or to whoever has the look.
    #[serde(default)]
    text: String,
    /// When the builder was asked whether more is to come.
    #[serde(default)]
    asked: Option<At>,
    /// The members that heard of the look, each with when it last did.
    #[serde(default)]
    heard: BTreeMap<String, At>,
    /// When somebody is to hear of the look next; none before the first time.
    #[serde(default)]
    next: Option<At>,
}

/// A merged row at one pass.
struct Merged<'p> {
    task: &'p Task,
    id: TaskId,
    row: &'p Row,
    requests: BTreeSet<PullRequestRef>,
    /// Reads the steps of its task's rows, for a row that has something to say of them.
    steps: &'p dyn Fn() -> Option<RowSteps>,
    now: Timestamp,
}

/// What a pass gathers.
#[derive(Default)]
struct Round {
    said: LastMergeTold,
    tells: Vec<Tell>,
    /// The asks that go out again with the same words.
    renewed: BTreeSet<String>,
    due: Option<Timestamp>,
    /// Who is at rest, once a look asked.
    at_rest: Option<Vec<Member>>,
}

impl Round {
    /// The pass has something to do again at `at`.
    fn wakes(&mut self, at: Timestamp) {
        self.due = Some(self.due.map_or(at, |due| due.min(at)));
    }

    /// Who is at rest, read once.
    fn at_rest(&mut self, looks: &impl Looks) -> &[Member] {
        self.at_rest.get_or_insert_with(|| {
            looks.at_rest().unwrap_or_else(|error| {
                tracing::warn!(%error, "co_watch::lastmerge: who is at rest did not read");
                Vec::new()
            })
        })
    }

    fn keeps(&mut self, merged: &Merged<'_>, said: Said) {
        let task = self.said.0.entry(merged.task.id.clone()).or_default();
        task.insert(merged.row.id().to_owned(), said);
    }
}

impl Merged<'_> {
    fn links(&self) -> String {
        self.requests.iter().map(|pr| format!("- {pr}\n")).collect()
    }

    /// What there is to see, as a line: its builder said it with a request, else the row's last step does.
    fn sight(&self) -> String {
        if let Some(look) = self.task.look_of(self.row.id()) {
            return format!(
                "How to see it: {}\nIt has to show: {}\n",
                look.how, look.shows
            );
        }
        let steps = (self.steps)();
        let last = steps
            .as_ref()
            .and_then(|steps| steps.of_row(self.row.id())?.iter().last());
        last.map_or(String::new(), |last| {
            format!("What to see: {}\n", last.text)
        })
    }

    /// The first open step that builds something.
    fn to_build(&self) -> Option<String> {
        let steps = (self.steps)()?;
        let step = steps.of_row(self.row.id())?.to_build()?;
        Some(step.text.to_string())
    }

    /// The question to the builder, `step` being the first open one that builds something.
    fn question(&self, step: &str) -> String {
        let (task, row) = (&self.id, self.row.id());
        format!(
            "{ASKS_OF_A_ROW}`{row}` of {task} is merged:\n{}Is more to come there? This step is open: {step}\n\
             Yes: `bin/co look later {task} {row} \"<what comes>\"`, and the row stays yours. No answer in ten minutes \
             is a no: you are done with it, and somebody else looks whether it works.",
            self.links()
        )
    }

    /// The offer of the look, which `builder` does not hear.
    fn offer(&self, builder: &str) -> String {
        let (task, row) = (&self.id, self.row.id());
        format!(
            "{LOOK_IS_FREE}row `{row}` of {task}.** {builder} built it, and what serves holds it:\n{}{}\
             `bin/co look take {task} {row}` makes the look yours: see live, in some 15 minutes, whether it works. Everybody \
             at rest hears of it, and the first take gets it.",
            self.links(),
            self.sight()
        )
    }

    /// The reminder of the look, which `holder` has.
    fn reminder(&self, look: &LastLook, holder: &Looker) -> String {
        let (task, row) = (&self.id, self.row.id());
        let waits = look.waits.as_ref();
        let waits =
            waits.map_or(String::new(), |on| format!("You said it waits for: {on}\n"));
        format!(
            "**The last look at row `{row}` of {task} is yours since {}.**\n{}{}{waits}\
             - It works: `bin/co look works {task} {row} \"<what, where, what it showed>\"` ends the row.\n\
             - It does not: `bin/co look fails {task} {row} \"<what you saw>\"` opens it for anybody.\n\
             - Nothing to see yet: `bin/co look waits {task} {row} \"<for what>\"`.",
            holder.at,
            self.links(),
            self.sight()
        )
    }

    /// Opens the look, once the builder does not say that more is to come; `before` is what was said of the same merges.
    fn opens(&self, before: Option<Said>, looks: &impl Looks, round: &mut Round) {
        let row = self.row.id();
        let Some(opened) = self.task.opens_look(row, self.requests.clone()) else {
            return;
        };
        let later = self.task.later.get(row);
        let later = later.filter(|later| later.requests == self.requests);
        let until = later.map(|later| Timestamp::from(later.at) + LATER);
        if let Some(until) = until.filter(|until| *until > self.now) {
            return round.wakes(until);
        }
        // Once its word ran out, the builder is asked anew.
        let asked = before
            .and_then(|said| Some((said.asked?, said)))
            .filter(|(asked, _)| later.is_none_or(|later| *asked > later.at));
        match asked {
            Some((asked, said)) => {
                let ends = Timestamp::from(asked) + ANSWER;
                if ends > self.now {
                    round.wakes(ends);
                    return round.keeps(self, said);
                }
            }
            None => {
                if let (Some(step), Some(take)) =
                    (self.to_build(), self.task.take_of(self.row))
                {
                    let text = self.question(&step);
                    round.tells.push(Tell::owed(&take.name, &text, Wake::Now));
                    round.renewed.insert(text.clone());
                    round.wakes(self.now + ANSWER);
                    let said = Said {
                        merged: self.requests.clone(),
                        text,
                        asked: Some(self.now.into()),
                        ..Said::default()
                    };
                    return round.keeps(self, said);
                }
            }
        }
        if let Err(error) = looks.open(&self.id, opened) {
            tracing::warn!(task = %self.id, row, %error, "co_watch::lastmerge: a look is opened at the next pass");
        }
    }

    /// Reminds `holder` of `look` each hour.
    fn reminds(
        &self,
        look: &LastLook,
        holder: &Looker,
        before: Option<Said>,
        round: &mut Round,
    ) {
        let last = before
            .as_ref()
            .and_then(|said| said.heard.get(&holder.member));
        let last = last.copied().filter(|last| *last > holder.at);
        let next = Timestamp::from(last.unwrap_or(holder.at)) + AGAIN;
        let mut said = before.unwrap_or_default();
        said.merged.clone_from(&self.requests);
        if next <= self.now {
            let text = self.reminder(look, holder);
            round
                .tells
                .push(Tell::owed(&holder.member, &text, Wake::Now));
            round.renewed.insert(text.clone());
            said.heard.insert(holder.member.clone(), self.now.into());
            said.text = text;
            round.wakes(self.now + AGAIN);
        } else {
            round.wakes(next);
        }
        round.keeps(self, said);
    }

    /// Offers the look, which nobody has, to those at rest who have not heard of it, then each hour to the next one.
    fn offers(&self, before: Option<Said>, looks: &impl Looks, round: &mut Round) {
        let mut said = before.unwrap_or_default();
        said.merged.clone_from(&self.requests);
        said.text = String::new();
        if let Some(next) = said
            .next
            .map(Timestamp::from)
            .filter(|next| *next > self.now)
        {
            round.wakes(next);
            return round.keeps(self, said);
        }
        let first = said.heard.values().min().copied();
        let since = |at: At| self.now.duration_since(at.into());
        let to_developers = first.is_some_and(|first| since(first) >= FIRST);
        let hour = said
            .heard
            .values()
            .max()
            .is_none_or(|last| since(*last) >= AGAIN);
        let builder = self.task.take_of(self.row);
        let builder = builder.map_or("", |take| take.name.as_str());
        let helps = |one: &Member| [RELEASE_OPERATOR, ASSISTANT].contains(&&*one.role);
        let mut takers: Vec<&Member> = round
            .at_rest(looks)
            .iter()
            .filter(|one| one.name != builder && (helps(one) || one.role == DEVELOPER))
            .collect();
        takers.sort_by_key(|one| (said.heard.get(&one.session).copied(), !helps(one)));
        let alone = to_developers || !takers.iter().any(|one| helps(one));
        let new = |one: &&Member| {
            !said.heard.contains_key(&one.session) && (alone || helps(one))
        };
        let mut hearers: Vec<Member> =
            takers.iter().copied().filter(new).cloned().collect();
        if hearers.is_empty() && hour {
            hearers.extend(takers.first().map(|one| (*one).clone()));
        }
        // Where nobody is at rest, it is asked again as soon as for developers.
        let wait = if alone && !hearers.is_empty() {
            AGAIN
        } else {
            FIRST
        };
        if !hearers.is_empty() {
            let text = self.offer(builder);
            for one in hearers {
                round
                    .tells
                    .push(Tell::notice(&one.session, &text, Wake::Now));
                said.heard.insert(one.session, self.now.into());
            }
        }
        said.next = Some((self.now + wait).into());
        round.wakes(self.now + wait);
        round.keeps(self, said);
    }
}

impl<G: GitHub + Send + Sync + 'static, L: Looks> Duty for LastMerge<G, L> {
    const REST: Duration = STORE_REST;
    const NAME: &'static str = "last-merge";
    const EVERY: Duration = EVERY;
    type Told = LastMergeTold;
    type Error = PassError;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(CountNews::of_the_store(&self.sends.room))))
    }

    fn next(&self, _now: Timestamp) -> Option<Timestamp> {
        self.due
    }

    fn pass(
        &mut self,
        told: &mut LastMergeTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let (tasks, hold, names) = self.staff.read(|index, roster| {
            let names = roster.members().iter().map(|one| one.name.clone());
            (
                index.shared(),
                roster.hold.clone(),
                names.collect::<BTreeSet<_>>(),
            )
        })?;
        let mut round = Round::default();
        let mut rows = Vec::new();
        for task in tasks.iter().filter(|task| task.open()) {
            let merged = task.merged_rows(None);
            if merged.is_empty() {
                continue;
            }
            match self.store.plan(&task.id) {
                Ok(plan) => {
                    let open = plan.unfinished().into_iter().filter_map(|row| {
                        let requests = merged.get(row.id())?.iter();
                        let requests: BTreeSet<PullRequestRef> =
                            requests.map(|(pr, _)| (*pr).clone()).collect();
                        let held = hold
                            .as_ref()
                            .is_some_and(|hold| hold.holds(&task.id, row.id()));
                        let whose = row.taker().is_some() && task.take_of(&row).is_some();
                        (whose && !held && row.on_hold().is_none())
                            .then_some((task, row, requests))
                    });
                    rows.extend(open);
                }
                Err(error) => {
                    tracing::warn!(task = %task.id, %error, "co_watch::lastmerge: a plan did not read");
                    if let Some(said) = told.0.get(&task.id) {
                        round.said.0.insert(task.id.clone(), said.clone());
                    }
                }
            }
        }
        let of_co = |pr: &&PullRequestRef| pr.repo.as_str() == PROGRAM_REPOSITORY;
        let unknown: BTreeSet<PullRequestRef> = rows
            .iter()
            .flat_map(|(_, _, requests)| requests)
            .filter(of_co)
            .filter(|pr| !self.holds.contains_key(*pr))
            .cloned()
            .collect();
        self.look_up(&unknown.into_iter().collect::<Vec<_>>())?;
        let looked = rows
            .iter()
            .any(|(task, row, _)| task.open_look(row.id()).is_some());
        let days = if looked {
            self.later_days(now)?
        } else {
            BTreeSet::new()
        };
        for (task, row, requests) in &rows {
            let Ok(id) = task.id.parse::<TaskId>() else {
                continue;
            };
            let before = told.0.get(&task.id).and_then(|rows| rows.get(row.id()));
            let before = before.filter(|said| said.merged == *requests).cloned();
            let merged = Merged {
                task,
                id: id.clone(),
                row,
                requests: requests.clone(),
                steps: &|| self.steps(task, &tasks),
                now,
            };
            let Some(look) = task.open_look(row.id()) else {
                merged.opens(before, &self.looks, &mut round);
                continue;
            };
            let ripe = requests
                .iter()
                .filter(of_co)
                .all(|pr| self.holds.get(pr).copied().unwrap_or(false));
            let day = Subtask {
                task: id.clone(),
                row: row.id().to_owned(),
            };
            if !ripe || days.contains(&day) {
                continue;
            }
            if row.builds() == Some(false) {
                let seen = "it changes no program, so there is nothing to look at";
                if let Err(error) = self.looks.close(&id, row.id(), seen.to_owned()) {
                    tracing::warn!(task = %id, row = row.id(), %error, "co_watch::lastmerge: a row that changes no program stays open");
                }
                continue;
            }
            match look.holder.as_ref().filter(|one| names.contains(&one.name)) {
                Some(holder) => merged.reminds(look, holder, before, &mut round),
                None => merged.offers(before, &self.looks, &mut round),
            }
        }
        for (task, rows) in &told.0 {
            for (row, before) in rows.iter().filter(|(_, said)| !said.text.is_empty()) {
                let after = round.said.0.get(task).and_then(|rows| rows.get(row));
                let stands = after.is_some_and(|after| after.text == before.text);
                if !stands || round.renewed.contains(&before.text) {
                    self.sends.take_back(&before.text)?;
                }
            }
        }
        self.due = round.due;
        *told = round.said;
        Ok(round.tells)
    }
}

impl<G: GitHub, L: Looks> LastMerge<G, L> {
    /// The duty of `program` over the store of `staff`, none where it knows no commit of its own.
    pub fn new(
        staff: Arc<KeptStaff>,
        sends: WatcherSends,
        github: Arc<G>,
        program: Option<Arc<dyn Program>>,
        looks: L,
    ) -> LastMerge<G, L> {
        LastMerge {
            store: Arc::clone(staff.store()),
            staff,
            sends,
            github,
            program,
            looks,
            holds: HashMap::new(),
            due: None,
        }
    }

    /// The rows that a member set a later look at, for a day still to come.
    fn later_days(&self, now: Timestamp) -> Result<BTreeSet<Subtask>, PassError> {
        let today = now.utc_day();
        let reminders = Reminders::of(&*self.store)?;
        let looks = reminders.looks();
        let to_come = looks
            .into_iter()
            .filter(|(reminder, _)| reminder.due.date() > today);
        Ok(to_come.map(|(_, look)| look.row.clone()).collect())
    }

    /// The steps of the rows of `task`, one of `tasks`; none where they do not read.
    fn steps(&self, task: &Arc<Task>, tasks: &[Arc<Task>]) -> Option<RowSteps> {
        match RowSteps::among(&*self.store, task, tasks) {
            Ok(steps) => Some(steps),
            Err(error) => {
                tracing::warn!(task = %task.id, %error, "co_watch::lastmerge: the steps did not read");
                None
            }
        }
    }

    /// Looks up whether the program holds each of `prs`, merges of co's code whose commits GitHub tells. A merge whose
    /// commit GitHub does not tell yet, as just after the merge, is asked about at the next pass.
    fn look_up(&mut self, prs: &[PullRequestRef]) -> Result<(), GitHubError> {
        let Some(program) = &self.program else {
            self.holds.extend(prs.iter().map(|pr| (pr.clone(), true)));
            return Ok(());
        };
        if prs.is_empty() {
            return Ok(());
        }
        let (settled, unread) =
            Answers::past_limit(self.github.settlements(prs), prs)?.apart();
        if !unread.is_empty() {
            tracing::warn!(%unread, "co_watch::lastmerge: they are asked about at the next pass");
        }
        for pr in prs {
            let Some(commit) =
                settled.get(pr).and_then(|settled| settled.commit.as_ref())
            else {
                continue;
            };
            self.holds.insert(pr.clone(), program.holds(commit)?);
        }
        Ok(())
    }
}
