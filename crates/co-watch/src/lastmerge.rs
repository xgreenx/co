//! The last merges: a row whose requests are all merged is done.
//!
//! Each pass ends the merged rows that are open yet, so a merge that nobody heard of ends its row too. Where steps that
//! build something are open, the builder is asked once whether more is to come, unless a member set a later look at the
//! row; and where rows wait for this one that nobody took, which of them its requests built already. No answer in ten
//! minutes is a no to both, and until then the row is open, so nobody is offered what waits for it. Where the builder is on
//! something else at the end, the word of the end names the open step. A row that somebody opened again waits for a new merge.
//!
//! The team lead hears once of each merged design of an open row, with the command that writes its rows into the plan.

use std::{
    cell::{
        LazyCell,
        RefCell,
    },
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    io,
    mem,
    ops::Not,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    ChangeName,
    MANAGER,
    PullRequestRef,
    Refusal,
    TaskId,
};
use co_ledger::Reminders;
use co_messages::{
    members::KeptStaff,
    messages::record::{
        Matter,
        Wake,
    },
    msg::notices::WatcherSends,
};
use co_store::{
    Plan,
    Row,
    order::Subtask,
    roster::Hold,
    stamp::UtcDay as _,
    steps::RowSteps,
    store::{
        ReadStore,
        StoreError,
    },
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
    de::IgnoredAny,
};

use crate::duty::{
    Duty,
    News,
    PassError,
    STORE_REST,
    Tell,
    To,
    news::CountNews,
};

/// The duty's name.
pub const NAME: &str = "last-merge";

/// How often the rows are read with no change of a task, at least: a plan that did not read is read again.
const EVERY: Duration = Duration::from_secs(60 * 60);
/// How long the builder has to say that more is to come.
const ANSWER: SignedDuration = SignedDuration::from_mins(10);
/// How long the word of a builder that more is to come stands with no further merge.
const LATER: SignedDuration = SignedDuration::from_hours(24);
/// How long the question waits for a builder that works on something else, before its time runs all the same.
const UNHEARD: SignedDuration = SignedDuration::from_hours(1);
/// How long after an end that was not written the next pass tries again.
const RETRY: SignedDuration = SignedDuration::from_mins(3);

/// Writes the ends into the plans and the tasks' logs.
pub trait RowEnds: Send + 'static {
    /// Ends `row` of `task`, whose `requests` are all merged. Answers what the members hear of the end; nothing where the row
    /// was over before.
    fn end(
        &self,
        task: &TaskId,
        row: &str,
        requests: &BTreeSet<ChangeName>,
    ) -> Result<Vec<Tell>, Refusal>;

    /// Lets whoever is free take `row`, whose design is merged, where that lists no rows for it. Whether it did.
    fn frees(&self, row: &Subtask) -> Result<bool, Refusal>;
}

/// The duty: one pass at each change of a task.
pub struct LastMerge<E> {
    /// The staff, whose tasks the pass reads.
    staff: Arc<KeptStaff>,
    /// The store, whose plans it reads.
    store: Arc<ReadStore>,
    /// Takes an ask back.
    sends: WatcherSends,
    /// Writes the ends.
    ends: E,
    /// When the last pass has something to do again.
    due: Option<Timestamp>,
}

/// Which rows of a task a merge is told by.
pub(crate) struct MergedRows<'t> {
    task: &'t Task,
    /// The owner's stop.
    hold: Option<&'t Hold>,
}

impl<'t> MergedRows<'t> {
    /// Those of `task`, under the owner's `hold`.
    pub(crate) fn of(task: &'t Task, hold: Option<&'t Hold>) -> MergedRows<'t> {
        MergedRows { task, hold }
    }

    /// Whether the owner's hold stops `row`.
    fn held(&self, row: &Row) -> bool {
        self.hold.is_some_and(|hold| hold.stops(self.task, row))
    }

    /// Whether somebody took `row`.
    fn taken(&self, row: &Row) -> bool {
        row.taker().is_some() && self.task.take_of(row).is_some()
    }

    /// Whether `row` waits for its last merge and for no person.
    fn opens(row: &Row) -> bool {
        row.open() && row.on_hold().is_none()
    }

    /// The names of those in `plan` whose row the merge of `pr` at `at` leaves with each request merged: the pass then
    /// asks them whether more is to come, or tells them that the row is done. A row without a state cell has no such end.
    pub(crate) fn owners(
        &self,
        plan: &Plan,
        pr: &PullRequestRef,
        at: At,
    ) -> BTreeSet<String> {
        let name = ChangeName::from(pr.clone());
        let merged = self.task.merged_rows(Some((&name, at)));
        let told = plan.every().iter().filter(|row| {
            let mut requests = merged.get(row.id()).into_iter().flatten();
            MergedRows::opens(row)
                && row.state.is_some()
                && !self.held(row)
                && requests.any(|(one, _)| self.task.is_one(*one, &name))
        });
        told.filter_map(|row| Some(self.task.take_of(row)?.name.clone()))
            .collect()
    }

    /// The names of those in `plan` who go on with a row after the merge of `pr` at `at`, each with the first such row:
    /// another request for it is open, and no stop holds it.
    pub(crate) fn open(
        &self,
        plan: &Plan,
        pr: &PullRequestRef,
        at: At,
    ) -> BTreeMap<String, Subtask> {
        let name = ChangeName::from(pr.clone());
        let merged = self.task.merged_rows(Some((&name, at)));
        let linked: BTreeSet<&str> = self
            .task
            .requests_with_rows(Of::Work)
            .filter(|(one, _)| self.task.is_one(*one, &name))
            .flat_map(|(_, rows)| rows.iter().map(String::as_str))
            .collect();
        let mut open = BTreeMap::new();
        for row in plan.every() {
            if MergedRows::opens(row)
                && row.state.is_some()
                && !self.held(row)
                && linked.contains(row.id())
                && !merged.contains_key(row.id())
                && let Some(take) = self.task.take_of(row)
                && let Ok(task) = self.task.id.parse()
            {
                let row = row.id().to_owned();
                open.entry(take.name.clone())
                    .or_insert(Subtask { task, row });
            }
        }
        open
    }
}

/// What was said of the merged rows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LastMergeTold {
    /// To whom an earlier version gave looks: it stands beside the tasks, so it has to be told from them.
    #[serde(default, rename = "offered", skip_serializing)]
    _given: IgnoredAny,
    /// Of each row alone, by task and row.
    #[serde(flatten)]
    rows: BTreeMap<String, BTreeMap<String, Said>>,
}

impl LastMergeTold {
    /// Where it keeps what was said of the merged design of `row`, beside what was said of the row's own work.
    fn design_of(row: &str) -> String {
        format!("design of {row}")
    }

    /// The asks that stand open, each once.
    fn texts(&self) -> BTreeSet<&str> {
        let said = self.rows.values().flat_map(BTreeMap::values);
        said.map(|said| said.text.as_str())
            .filter(|text| !text.is_empty())
            .collect()
    }
}

/// What was said of one row.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Said {
    /// The merged requests it was about.
    merged: BTreeSet<ChangeName>,
    /// What was said, where that stands open until the row moves on.
    #[serde(default)]
    text: String,
    /// When the builder was asked whether more is to come.
    #[serde(default)]
    asked: Option<At>,
    /// When its builder last worked on something else since, so that the question lay unheard at the row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    left: Option<At>,
    /// Of a design, whether it was read if it lists rows; the version before read none.
    #[serde(default, skip_serializing_if = "Not::not")]
    rows_read: bool,
}

/// A merged row at one pass.
struct Merged<'p> {
    task: &'p Arc<Task>,
    subtask: Subtask,
    row: &'p Row,
    requests: BTreeSet<ChangeName>,
    /// Whether the builder of a row works on something else now.
    is_left: &'p dyn Fn(&Subtask) -> bool,
    /// Reads the steps of a task's rows, for a row that has something to say of them.
    steps: &'p dyn Fn(&Arc<Task>) -> Option<Arc<RowSteps>>,
    /// Which rows wait for a row, read once for all of them.
    behind: &'p dyn Fn(&Subtask) -> Vec<Subtask>,
    now: Timestamp,
}

/// What only the builder of a merged row knows: whether more is to come, and what else its requests built.
struct Question {
    subtask: Subtask,
    requests: BTreeSet<ChangeName>,
    /// Its part of the message to the builder.
    words: String,
}

/// What a pass gathers.
#[derive(Default)]
struct Round {
    said: LastMergeTold,
    tells: Vec<Tell>,
    /// The questions of this pass, each with the builder that it goes to.
    questions: Vec<(String, Question)>,
    due: Option<Timestamp>,
}

impl Round {
    /// Frees `row` where its merged design leaves it one piece, and tells `lead` what became of it, once for the same merged
    /// designs.
    fn design(
        &mut self,
        (task, row): (&Task, &Row),
        lead: &str,
        (told, ends): (&LastMergeTold, &impl RowEnds),
        now: Timestamp,
    ) {
        let of_row = |(pr, rows): &(&ChangeName, &[String])| {
            rows.iter().any(|one| one == row.id()) && task.merged(*pr)
        };
        let merged = task
            .requests_with_rows(Of::Design)
            .filter(of_row)
            .map(|(pr, _)| pr.clone());
        let merged: BTreeSet<ChangeName> = merged.collect();
        let Some(last) = task.merged_design(row.id()) else {
            return;
        };
        let (id, name) = (&task.id, LastMergeTold::design_of(row.id()));
        let before = told.rows.get(id).and_then(|rows| rows.get(&name));
        let before = before.filter(|said| said.merged == merged);
        let said = match before {
            Some(said) if said.rows_read => Some(said.clone()),
            _ => {
                let freed = task.id.parse().map_err(Refusal::of).and_then(|task| {
                    let row = row.id().to_owned();
                    ends.frees(&Subtask { task, row })
                });
                let text = match freed {
                    Ok(true) => {
                        let text = format!(
                            "**The design of row `{row}` of {id} is merged:** {last}\nIt lists no rows, so `{row}` is free as one \
                             piece.",
                            row = row.id()
                        );
                        self.tells.push(Tell::notice(lead, &text, Wake::Ride));
                        // Nobody has to act on it, so nothing of it stands open.
                        Some(String::new())
                    }
                    Ok(false) => {
                        let text = format!(
                            "**The design of row `{row}` of {id} is merged:** {last}\n`bin/co plan split {id}/{row}` puts the rows \
                             of its `rows.md` into the plan in the place of `{row}`.",
                            row = row.id()
                        );
                        if before.is_none_or(|said| said.text != text) {
                            self.tells.push(Tell::owed(lead, &text, Wake::Now));
                        }
                        Some(text)
                    }
                    Err(error) => {
                        tracing::warn!(%error, task = %id, row = row.id(), "co_watch::lastmerge: whether a merged design lists rows is not known yet");
                        self.wakes(now + RETRY);
                        None
                    }
                };
                match text {
                    Some(text) => Some(Said {
                        merged,
                        text,
                        rows_read: true,
                        ..Said::default()
                    }),
                    // What was said stands until an answer comes: dropped, it goes out a second time.
                    None => before.cloned(),
                }
            }
        };
        let Some(said) = said else {
            return;
        };
        self.said
            .rows
            .entry(id.clone())
            .or_default()
            .insert(name, said);
    }

    /// The pass has something to do again at `at`.
    fn wakes(&mut self, at: Timestamp) {
        self.due = Some(self.due.map_or(at, |due| due.min(at)));
    }

    fn keeps(&mut self, merged: &Merged<'_>, said: Said) {
        let task = self.said.rows.entry(merged.task.id.clone()).or_default();
        task.insert(merged.row.id().to_owned(), said);
    }

    /// Asks the builder of each row, at that row: a notice, since no answer is one too, so nobody's turn waits for it.
    fn asks(&mut self, now: Timestamp) {
        for (builder, one) in mem::take(&mut self.questions) {
            let text = format!(
                "{}No answer in ten minutes is a no: the row is done then.",
                one.words
            );
            let to = To::piece(builder, [one.subtask.clone()]);
            let of = Matter::Row(one.subtask.clone());
            self.tells.push(Tell::notice(to, text, Wake::Now).of(of));
            self.wakes(now + ANSWER);
            let said = Said {
                merged: one.requests,
                asked: Some(now.into()),
                ..Said::default()
            };
            let Subtask { task, row } = one.subtask;
            let task = self.said.rows.entry(task.into()).or_default();
            task.insert(row, said);
        }
    }
}

impl Merged<'_> {
    fn links(&self) -> String {
        self.requests.iter().map(|pr| format!("- {pr}\n")).collect()
    }

    /// The first open step that builds something.
    fn to_build(&self) -> Option<String> {
        let steps = (self.steps)(self.task)?;
        let step = steps.of_row(self.row.id())?.to_build()?;
        Some(step.text.to_string())
    }

    /// Its part of the question to the builder, `step` being the first open one that builds something and `behind` the rows
    /// that wait for this one; none where there is nothing to ask.
    fn question(&self, step: Option<&str>, behind: &[Subtask]) -> Option<String> {
        if step.is_none() && behind.is_empty() {
            return None;
        }
        let Subtask { task, row } = &self.subtask;
        let mut words = format!(
            "Each request linked for your row `{row}` of {task} is merged:\n{}",
            self.links()
        );
        if let Some(step) = step {
            words += &format!(
                "Is more to come there? This step is open: {step}\n\
                 Yes: `bin/co look later {task} {row} \"<what comes>\"`, and the row stays yours.\n"
            );
        }
        if !behind.is_empty() {
            let names: Vec<String> = behind.iter().map(ToString::to_string).collect();
            words += &format!(
                "Have they built one of these too, which wait for it? {}\n\
                 Yes: `bin/co look built {task} {row} <row>...` with each that is built whole. It ends with your requests, and \
                 nobody begins it.\n",
                names.join(", ")
            );
        }
        Some(words)
    }

    /// What the word of the end adds where the builder went on to something else and never said whether more is to come: the
    /// open step, and how the row opens again; none where no step that builds something is open.
    fn unanswered(&self) -> Option<String> {
        let step = self.to_build()?;
        let Subtask { task, row } = &self.subtask;
        Some(format!(
            "\nIts builder went on to something else and did not say whether more is to come. This step is open: {step}\n\
             Is it missing? `bin/co look fails {task} {row} \"<what is missing>\"` frees the row again."
        ))
    }

    /// Ends the row, once the builder does not say that more is to come; `before` is what was said of the same merges.
    /// Where a member `set` a later look at the row, the builder is not asked whether more is to come.
    fn ends(
        &self,
        before: Option<Said>,
        set: bool,
        ends: &impl RowEnds,
        round: &mut Round,
    ) {
        let row = self.row.id();
        let later = self.task.later.get(row);
        let later = later.filter(|later| later.requests == self.requests);
        let until = later.map(|later| Timestamp::from(later.at) + LATER);
        if let Some(until) = until.filter(|until| *until > self.now) {
            return round.wakes(until);
        }
        let behind = (self.behind)(&self.subtask);
        // Once its word ran out, the builder is asked anew.
        let asked = before
            .and_then(|said| Some((said.asked?, said)))
            .filter(|(asked, _)| later.is_none_or(|later| *asked > later.at));
        let asked = match asked {
            _ if set && behind.is_empty() => None,
            Some((asked, said)) => {
                let unheard = Timestamp::from(asked) + UNHEARD;
                if self.now < unheard && (self.is_left)(&self.subtask) {
                    round.wakes(unheard.min(self.now + ANSWER));
                    let left = Some(self.now.into());
                    return round.keeps(self, Said { left, ..said });
                }
                let ends = Timestamp::from(said.left.unwrap_or(asked)) + ANSWER;
                if ends > self.now {
                    round.wakes(ends);
                    return round.keeps(self, said);
                }
                Some(said)
            }
            None => {
                let step = if set { None } else { self.to_build() };
                if let (Some(words), Some(take)) = (
                    self.question(step.as_deref(), &behind),
                    self.task.take_of(self.row),
                ) {
                    let question = Question {
                        subtask: self.subtask.clone(),
                        requests: self.requests.clone(),
                        words,
                    };
                    return round.questions.push((take.name.clone(), question));
                }
                None
            }
        };
        match ends.end(&self.subtask.task, row, &self.requests) {
            Ok(mut tells) => {
                if asked.is_some()
                    && !set
                    && (self.is_left)(&self.subtask)
                    && let Some(open) = self.unanswered()
                {
                    tells.iter_mut().for_each(|tell| tell.text += &open);
                }
                round.tells.extend(tells);
            }
            Err(error) => {
                tracing::warn!(task = %self.subtask.task, row, %error, "co_watch::lastmerge: a merged row is ended at the next pass");
                round.wakes(self.now + RETRY);
                // The builder had its time to answer: the next pass does not ask again.
                if let Some(said) = asked {
                    round.keeps(self, said);
                }
            }
        }
    }
}

impl<E: RowEnds> Duty for LastMerge<E> {
    const REST: Duration = STORE_REST;
    const NAME: &'static str = NAME;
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
        let (tasks, hold, gone) = self.staff.read(|index, roster| {
            (
                index.shared(),
                roster.hold.clone(),
                roster.gone(&self.sends.settings.now().limits),
            )
        })?;
        let mut round = Round::default();
        let mut rows = Vec::new();
        for task in tasks.iter().filter(|task| task.open()) {
            if !task
                .requests_with_rows(Of::Design)
                .any(|(pr, _)| task.merged(pr))
            {
                continue;
            }
            let plan = match self.store.plan(&task.id) {
                Ok(plan) => plan,
                Err(error) => {
                    tracing::warn!(task = %task.id, %error, "co_watch::lastmerge: a plan did not read, so nobody hears of its designs");
                    continue;
                }
            };
            let held =
                |row: &Row| hold.as_ref().is_some_and(|hold| hold.stops(task, row));
            let lead = task.lead(&gone).unwrap_or(MANAGER);
            for row in plan.open_rows().iter().filter(|row| !held(row)) {
                round.design((task, row), lead, (told, &self.ends), now);
            }
        }
        for task in tasks.iter() {
            match self.rows(task, hold.as_ref()) {
                Ok(own) => {
                    rows.extend(own.into_iter().map(|(row, prs)| (task, row, prs)))
                }
                Err(error) => {
                    tracing::warn!(task = %task.id, %error, "co_watch::lastmerge: a plan did not read");
                    if let Some(said) = told.rows.get(&task.id) {
                        round.said.rows.insert(task.id.clone(), said.clone());
                    }
                }
            }
        }
        let days = if rows.is_empty() {
            BTreeSet::new()
        } else {
            self.later_days(now)?
        };
        // One task's take long to work out, and many of its rows ask after a new version.
        let read = RefCell::<HashMap<String, Option<Arc<RowSteps>>>>::default();
        let steps = |task: &Arc<Task>| {
            let mut read = read.borrow_mut();
            let steps = read.entry(task.id.clone());
            steps
                .or_insert_with(|| self.steps(task, &tasks).map(Arc::new))
                .clone()
        };
        // Most passes ask no builder, and then no plan is read for it.
        let waits = LazyCell::new(|| self.waits_of(&tasks));
        let behind = |row: &Subtask| waits.get(row).cloned().unwrap_or_default();
        let is_left = |row: &Subtask| self.sends.room.read(|room| room.is_left(row));
        for (task, row, requests) in &rows {
            let Ok(id) = task.id.parse::<TaskId>() else {
                continue;
            };
            let subtask = Subtask {
                task: id,
                row: row.id().to_owned(),
            };
            let before = told.rows.get(&task.id).and_then(|rows| rows.get(row.id()));
            let before = before.filter(|said| said.merged == *requests).cloned();
            let merged = Merged {
                task,
                subtask: subtask.clone(),
                row,
                requests: requests.clone(),
                is_left: &is_left,
                steps: &steps,
                behind: &behind,
                now,
            };
            merged.ends(before, days.contains(&subtask), &self.ends, &mut round);
        }
        round.asks(now);
        // One text stands at each of the rows that it asks about, and stays open while one of them has it.
        let stand = round.said.texts();
        for text in told.texts() {
            if !stand.contains(text) {
                self.sends.take_back(text)?;
            }
        }
        self.due = round.due;
        *told = round.said;
        Ok(round.tells)
    }
}

impl<E: RowEnds> LastMerge<E> {
    /// The duty over the store of `staff`.
    pub fn new(staff: Arc<KeptStaff>, sends: WatcherSends, ends: E) -> LastMerge<E> {
        LastMerge {
            store: Arc::clone(staff.store()),
            staff,
            sends,
            ends,
            due: None,
        }
    }

    /// The open rows of `task` that somebody took and whose requests are all merged, each with those: the ones that end it.
    /// None that the owner's `hold` or a person holds, nor one of a table without a `state` column, which can't say that it is
    /// over.
    fn rows(
        &self,
        task: &Task,
        hold: Option<&Hold>,
    ) -> Result<Vec<(Row, BTreeSet<ChangeName>)>, StoreError> {
        let merged = match task.open() {
            true => task.merged_rows(None),
            false => BTreeMap::new(),
        };
        if merged.is_empty() {
            return Ok(Vec::new());
        }
        let requests = |row: &Row| -> Option<BTreeSet<ChangeName>> {
            let merged = merged.get(row.id())?.iter().map(|(pr, _)| (*pr).clone());
            Some(merged.collect()).filter(|merged| task.ends_by(row.id(), merged))
        };
        let plan = self.store.plan(&task.id)?;
        let rows = MergedRows::of(task, hold);
        let whose = plan.every().iter().filter(|row| {
            row.state.is_some()
                && MergedRows::opens(row)
                && !rows.held(row)
                && rows.taken(row)
        });
        Ok(whose
            .filter_map(|row| Some((row.clone(), requests(row)?)))
            .collect())
    }

    /// The open rows of `tasks` that nobody took, by each row that they wait for.
    fn waits_of(&self, tasks: &[Arc<Task>]) -> BTreeMap<Subtask, Vec<Subtask>> {
        let mut behind = BTreeMap::<Subtask, Vec<Subtask>>::new();
        for task in tasks.iter().filter(|task| task.open()) {
            let (Ok(id), Ok(plan)) =
                (task.id.parse::<TaskId>(), self.store.plan(&task.id))
            else {
                tracing::warn!(task = %task.id, "co_watch::lastmerge: a plan did not read, so no builder is asked about its rows");
                continue;
            };
            let free = plan
                .every()
                .iter()
                .filter(|row| !row.ended() && row.taker().is_none());
            for row in free {
                let one = Subtask {
                    task: id.clone(),
                    row: row.id().to_owned(),
                };
                for other in row.rows_before(&id) {
                    behind.entry(other).or_default().push(one.clone());
                }
            }
        }
        behind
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
}
