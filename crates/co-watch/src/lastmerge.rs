//! Rows whose requests are all in: the member who took a row whose linked pull requests are all settled, one at least
//! merged, gets one open ask to end the row or to say what is left. A row with a request of co's own code is asked once
//! the program that serves holds each of its merges, with the row's name and its `Done:` sentence as what to look at,
//! and again each hour while the row stands with none of its steps left; a merge whose commit GitHub does not tell yet
//! is looked up again at the next pass, and a program that knows no commit of its own asks once at the merge. Any other
//! row is asked at the merge and again each day. The ask ends with `co finish`, and the watcher takes it back once the
//! row ends, changes hands or has an open request again, and while a later look at it (`co remind`) is set for a day to come; one asked because the program held its merges stays when an
//! older program serves again.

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
    PullRequestRef,
    company::PROGRAM_REPOSITORY,
};
use co_github::{
    Answers,
    GitHub,
    GitHubError,
};
use co_ledger::Reminders;
use co_messages::{
    members::{
        KeptStaff,
        Staff as _,
    },
    messages::record::Wake,
    msg::notices::WatcherSends,
};
use co_store::{
    Label,
    Plan,
    Row,
    steps::RowSteps,
    store::ReadStore,
    task::{
        Take,
        Task,
        Tasks as _,
    },
};
use co_usage::stamp::UtcDay as _;
use indexmap::IndexMap;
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

/// How the question to a row's owner begins; its row and task follow, then ` is merged`.
pub const ASKS_OF_A_ROW: &str = "Each request linked for your row ";
/// How often the rows are read with no change of a task, at least: a plan that did not read is read again.
const EVERY: Duration = Duration::from_secs(60 * 60);

/// How long after an ask for the look at a live row the same is asked again.
const LOOK_AGAIN: SignedDuration = SignedDuration::from_hours(1);

/// How long after the last merge, and after each ask since, a row that changes other code than co's is asked about again.
const EACH: SignedDuration = SignedDuration::from_hours(24);

/// The duty: one pass at each change of a task.
pub struct LastMerge<G> {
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
    /// Whether the program holds each merge of co's code that a pass found the commit of: the program does not change
    /// while it runs, nor does a merge's commit.
    holds: HashMap<PullRequestRef, Holds>,
}

/// Whether the program that serves holds a merge of co's code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Holds {
    Yes,
    No,
    /// The program knows no commit of its own.
    Unknown,
}

/// When rows are asked about.
#[derive(Clone, Copy)]
pub(crate) struct Moment<'h> {
    pub(crate) now: Timestamp,
    /// Whether the program holds each merge of co's code; one it does not name is not held yet.
    pub(crate) holds: &'h HashMap<PullRequestRef, Holds>,
}

/// What an ask came with, so that the next one comes once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum With {
    /// The version of co that served, in an ask of an earlier co, which asked again at each version.
    Version(String),
    /// How many days had passed since the last merge.
    Day(i64),
    /// The program that serves holds each merge of co's code.
    Held,
    /// The program knows no commit of its own, so whether it holds a merge of co's code is unknown: asked about once.
    Once,
}

/// The asks made, by task and row. One that was answered stays, so the same merges are not asked about again.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LastMergeTold(BTreeMap<String, BTreeMap<String, Ask>>);

/// An ask that was made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Ask {
    /// Whom it asks, by the name in the row's owner cell.
    member: String,
    /// The merged requests it names.
    merged: BTreeSet<PullRequestRef>,
    /// What it says.
    text: String,
    /// What it came with; none in a line of an earlier version.
    #[serde(default)]
    with: Option<With>,
    /// When it asked for the look at a live row; none for any other ask, and in a line of an earlier version.
    #[serde(default)]
    looked: Option<At>,
}

impl Ask {
    /// Whether it asked for the look at a live row so long ago that it is due again.
    fn looks_again(&self, now: Timestamp) -> bool {
        let since = |looked: At| now.duration_since(looked.into());
        self.with == Some(With::Held)
            && self.looked.is_none_or(|looked| since(looked) >= LOOK_AGAIN)
    }
}

/// The merged requests of one task's rows that have no open one, by row, each with when its merge was recorded.
pub(crate) struct Merged {
    task: String,
    /// The takes that wrote its owner cells, by row.
    takes: IndexMap<String, Take>,
    rows: BTreeMap<String, Vec<(PullRequestRef, At)>>,
}

impl Merged {
    /// Those of `task`; none where it is over or no row of it has one.
    fn of(task: &Task) -> Option<Merged> {
        Merged::with(task, None)
    }

    /// The same once `coming`, a request and when it merged, is recorded.
    pub(crate) fn with(
        task: &Task,
        coming: Option<(&PullRequestRef, At)>,
    ) -> Option<Merged> {
        if !task.open() {
            return None;
        }
        let rows = task.merged_rows(coming).into_iter();
        let rows = rows.map(|(row, merged)| {
            let merged = merged.into_iter().map(|(pr, at)| (pr.clone(), at));
            (row.to_owned(), merged.collect())
        });
        let rows: BTreeMap<String, Vec<(PullRequestRef, At)>> = rows.collect();
        (!rows.is_empty()).then(|| Merged {
            task: task.id.clone(),
            takes: task.row_takes.clone(),
            rows,
        })
    }

    /// The merges of co's code among them, of rows whose ask is not yet settled by `told`.
    fn of_co<'m>(
        &'m self,
        told: Option<&'m BTreeMap<String, Ask>>,
    ) -> impl Iterator<Item = &'m PullRequestRef> {
        let rows = self.rows.iter().filter(move |(id, merged)| {
            let held = told
                .and_then(|asks| asks.get(*id))
                .filter(|ask| ask.with == Some(With::Held));
            !held.is_some_and(|ask| merged.iter().all(|(pr, _)| ask.merged.contains(pr)))
        });
        let prs = rows.flat_map(|(_, merged)| merged.iter().map(|(pr, _)| pr));
        prs.filter(|pr| pr.repo.as_str() == PROGRAM_REPOSITORY)
    }

    /// The members, by the names in the owner cells of `plan`, whose ask names `pr`.
    pub(crate) fn askers_of(
        &self,
        pr: &PullRequestRef,
        plan: &Plan,
        moment: Moment<'_>,
    ) -> Vec<String> {
        let asks = self
            .asks(plan, moment, None)
            .into_values()
            .filter(|ask| ask.merged.contains(pr));
        asks.map(|ask| ask.member).collect()
    }

    /// The ask that each row of `plan` calls for at `moment`, after the asks `told` made.
    fn asks(
        &self,
        plan: &Plan,
        moment: Moment<'_>,
        told: Option<&BTreeMap<String, Ask>>,
    ) -> BTreeMap<String, Ask> {
        let rows = plan.unfinished();
        let asks = self.rows.iter().filter_map(|(id, merged)| {
            let row = rows.iter().find(|row| row.id() == id)?;
            let before = told.and_then(|asks| asks.get(id));
            Some((id.clone(), self.ask(row, merged, moment, before)?))
        });
        asks.collect()
    }

    /// The ask about `row`; none while nobody took it, a person holds it, or the program that serves lacks a merge of
    /// co's code that `before`, the ask made last, did not find held.
    fn ask(
        &self,
        row: &Row,
        merged: &[(PullRequestRef, At)],
        moment: Moment<'_>,
        before: Option<&Ask>,
    ) -> Option<Ask> {
        let member = row.taker().filter(|_| row.on_hold().is_none())?;
        row.taken_in(&self.takes)?;
        let last = merged.iter().map(|(_, at)| *at).max()?;
        let of_co = merged
            .iter()
            .filter(|(pr, _)| pr.repo.as_str() == PROGRAM_REPOSITORY);
        let holds: Vec<Holds> = of_co
            .map(|(pr, _)| moment.holds.get(pr).copied().unwrap_or(Holds::No))
            .collect();
        let merged: BTreeSet<PullRequestRef> =
            merged.iter().map(|(pr, _)| pr.clone()).collect();
        let held = before
            .filter(|before| before.with == Some(With::Held) && before.merged == merged);
        let with = if held.is_some() {
            With::Held
        } else if holds.is_empty() {
            With::Day(moment.now.duration_since(last.into()).as_hours() / EACH.as_hours())
        } else if holds.contains(&Holds::No) {
            return None;
        } else if holds.contains(&Holds::Unknown) {
            With::Once
        } else {
            With::Held
        };
        if let Some(held) = held.filter(|held| held.member == member) {
            return Some(held.clone());
        }
        let (task, id) = (&self.task, row.id());
        let links: String = merged.iter().map(|pr| format!("- {pr}\n")).collect();
        let finish = format!(
            "`bin/co finish {task} {id} --seen \"<what, where, what it showed>\"`"
        );
        let text = match with {
            With::Held if row.builds() == Some(false) => format!(
                "{ASKS_OF_A_ROW}`{id}` of {task} is merged, and the co that serves holds them:\n\
                 {links}It changes no program, so there is nothing to look at: `bin/co finish {task} {id}` ends it, and \
                 you are free. Is something left? Link its next request with `bin/co pr link`."
            ),
            With::Held => {
                let label = Label::from(row.label.as_str());
                let done = row
                    .sentences()
                    .into_iter()
                    .find(|sentence| sentence.starts_with("Done:"));
                let look = done.map_or(String::new(), |done| {
                    format!(" {}.", done.trim_end_matches('.'))
                });
                format!(
                    "{ASKS_OF_A_ROW}`{id}` of {task} is merged, and the co that serves holds them:\n\
                     {links}Look at it live, once, 15 minutes: {}.{look} Seen it work? {finish} ends the row, what \
                     waits for it starts, and you are free; whether it still works on a later day, `bin/co remind add <day> \
                     \"<what to see, and the number to compare>\" --row {task}/{id}` asks you then. Not seen yet, since what \
                     shows it is still to come? The row stays open: with the same reminder for the day it comes nobody asks \
                     you before, and you are free until then. Is something left? Link its next request with `bin/co pr link`.",
                    label.name
                )
            }
            With::Version(_) | With::Day(_) | With::Once => {
                let again = match with {
                    With::Day(_) => "later",
                    _ => "after the row's next merge",
                };
                format!(
                    "{ASKS_OF_A_ROW}`{id}` of {task} is merged:\n{links}Is it live, and did you see it \
                 work? {finish} ends the row, and what waits for it starts. Is something left? Link its next request \
                 with `bin/co pr link`. Not live yet, or more to come? Answer `bin/co msg taken` with this message's \
                 id: you are asked again {again}."
                )
            }
        };
        Some(Ask {
            member: member.to_owned(),
            text,
            merged,
            looked: (with == With::Held).then(|| moment.now.into()),
            with: Some(with),
        })
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for LastMerge<G> {
    const REST: Duration = STORE_REST;
    const NAME: &'static str = "last-merge";
    const EVERY: Duration = EVERY;
    type Told = LastMergeTold;
    type Error = PassError;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(CountNews::of_the_store(&self.sends.room))))
    }

    fn pass(
        &mut self,
        told: &mut LastMergeTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let (tasks, hold) = self
            .staff
            .read(|index, roster| (index.shared(), roster.hold.clone()))?;
        let merged: Vec<Merged> =
            tasks.iter().filter_map(|task| Merged::of(task)).collect();
        let directory = self.staff.reach()?.directory;
        let of_co = merged
            .iter()
            .flat_map(|merged| merged.of_co(told.0.get(&merged.task)));
        let unknown: BTreeSet<PullRequestRef> = of_co
            .filter(|pr| !self.holds.contains_key(*pr))
            .cloned()
            .collect();
        self.look_up(&unknown.into_iter().collect::<Vec<_>>())?;
        let moment = Moment {
            now,
            holds: &self.holds,
        };
        let mut wanted = BTreeMap::new();
        for merged in merged {
            let id = merged.task.clone();
            let mut asks = match self.store.plan(&id) {
                Ok(plan) => merged.asks(&plan, moment, told.0.get(&id)),
                Err(error) => {
                    tracing::warn!(task = %id, %error, "co_watch::lastmerge: a plan did not read");
                    told.0.get(&id).cloned().unwrap_or_default()
                }
            };
            let due = asks.iter_mut().filter(|(row, ask)| {
                let held = hold.as_ref().is_some_and(|hold| hold.holds(&id, row));
                ask.looks_again(now) && !held
            });
            let due: Vec<(&String, &mut Ask)> = due.collect();
            if !due.is_empty()
                && let Some(steps) = self.steps(&id, &tasks)
            {
                for (row, ask) in due {
                    // Nothing is left of the row but the look at it live: no step of it that builds something is open.
                    if steps
                        .of_row(row)
                        .is_none_or(|steps| steps.to_build().is_none())
                    {
                        ask.looked = Some(now.into());
                    }
                }
            }
            wanted.insert(id, asks);
        }
        self.rest(&mut wanted, now)?;
        let mut tells = Vec::new();
        for (task, asks) in &told.0 {
            for (row, ask) in asks {
                if wanted.get(task).and_then(|asks| asks.get(row)) != Some(ask) {
                    self.sends.take_back(&ask.text)?;
                }
            }
        }
        for (task, asks) in &wanted {
            for (row, ask) in asks {
                if told.0.get(task).and_then(|asks| asks.get(row)) == Some(ask) {
                    continue;
                }
                for to in directory.resolve(&ask.member).unwrap_or_default() {
                    tells.push(Tell::owed(&to, &ask.text, Wake::Now));
                }
            }
        }
        wanted.retain(|_, asks| !asks.is_empty());
        told.0 = wanted;
        Ok(tells)
    }
}

impl<G: GitHub> LastMerge<G> {
    /// The duty of `program`, none where it knows no commit of its own.
    pub fn new(
        staff: Arc<KeptStaff>,
        store: Arc<ReadStore>,
        sends: WatcherSends,
        github: Arc<G>,
        program: Option<Arc<dyn Program>>,
    ) -> LastMerge<G> {
        LastMerge {
            staff,
            store,
            sends,
            github,
            program,
            holds: HashMap::new(),
        }
    }

    /// Takes out of `asks` those for the look at a live row whose member set one for a later day.
    fn rest(
        &self,
        asks: &mut BTreeMap<String, BTreeMap<String, Ask>>,
        now: Timestamp,
    ) -> Result<(), PassError> {
        let looks = |ask: &Ask| ask.with == Some(With::Held);
        if !asks.values().flat_map(BTreeMap::values).any(looks) {
            return Ok(());
        }
        let today = now.utc_day();
        for (reminder, look) in Reminders::of(&*self.store)?.looks() {
            if reminder.due.date() > today
                && let Some(asks) = asks.get_mut(look.row.task.as_str())
            {
                asks.retain(|row, ask| *row != look.row.row || !looks(ask));
            }
        }
        Ok(())
    }

    /// The steps of the rows of the task `id`, one of `tasks`; none where they do not read.
    fn steps(&self, id: &str, tasks: &[Arc<Task>]) -> Option<RowSteps> {
        let task = tasks.iter().find(|task| task.id == id)?;
        match RowSteps::among(&*self.store, task, tasks) {
            Ok(steps) => Some(steps),
            Err(error) => {
                tracing::warn!(task = %id, %error, "co_watch::lastmerge: the steps did not read");
                None
            }
        }
    }

    /// Looks up whether the program holds each of `prs`, merges of co's code whose commits GitHub tells. A merge whose
    /// commit GitHub does not tell yet, as just after the merge, is asked about at the next pass.
    fn look_up(&mut self, prs: &[PullRequestRef]) -> Result<(), GitHubError> {
        let Some(program) = &self.program else {
            self.holds
                .extend(prs.iter().map(|pr| (pr.clone(), Holds::Unknown)));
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
            let holds = match program.holds(commit)? {
                true => Holds::Yes,
                false => Holds::No,
            };
            self.holds.insert(pr.clone(), holds);
        }
        Ok(())
    }
}
