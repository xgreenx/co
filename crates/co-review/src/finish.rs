//! `co finish`: a member ends a plan row with what it leaves, or its lead gives the row up.

use std::{
    collections::BTreeSet,
    convert::Infallible,
    fmt,
    path::{
        Path,
        PathBuf,
    },
    str::FromStr,
    sync::Arc,
};

use co_core::{
    AsksBy,
    At,
    Body,
    DecisionId,
    Finished,
    MANAGER,
    NamesChange,
    PartEnd,
    PrState,
    PullRequestRef,
    Refusal,
    RowEnd as RowEndToml,
    TEAM_LEAD,
    TaskId,
};
use co_github::GitHub;
use co_ledger::decisions::{
    Ledger,
    OrderWords,
};
use co_messages::envelope::MessageId;
use co_store::{
    LastPlanned,
    Plan,
    Row,
    Wait,
    Waits,
    called::called,
    order::Subtask,
    raised::TaskQuestions,
    roster::Roster,
    store::Write,
    task::{
        Of,
        Task,
        Tasks,
    },
};
use jiff::Timestamp;

use crate::{
    company::{
        Company,
        CompanyError,
        NotOne as _,
    },
    hindsight::{
        Met,
        RedRun,
        RowRuns,
        RunsOf,
        TellsRuns,
        What,
        Work,
    },
    plan::{
        Ended,
        HandFile,
        Planned,
        Question,
    },
};

pub(crate) mod fault;
pub(crate) mod met;
mod seen;
pub(crate) mod whole;
use fault::Speaker;
use met::Asked;
pub use met::{
    MetAnswer,
    MetAnswerError,
};
pub use seen::{
    LiveLook,
    LiveLookError,
};
pub use whole::{
    Part,
    PartError,
};

/// What a row leaves, by which its end is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proof {
    /// A pull request, merged.
    Request(PullRequestRef),
    /// A decision of the owner.
    Decision(DecisionId),
    /// A message that answers.
    Message(MessageId),
    /// Another page: a release, a run, a comment.
    Link(String),
    /// A file on this computer.
    File(PathBuf),
}

impl Proof {
    /// It, a file by its whole path from the folder `from`, so that it names the file from any folder.
    pub fn from_folder(self, from: &Path) -> Proof {
        match self {
            Proof::File(file) => Proof::File(from.join(file)),
            other => other,
        }
    }
}

impl FromStr for Proof {
    type Err = Infallible;

    fn from_str(text: &str) -> Result<Proof, Infallible> {
        Ok(if let Ok(request) = text.parse() {
            Proof::Request(request)
        } else if let Ok(decision) = text.parse() {
            Proof::Decision(decision)
        } else if let Ok(message) = text.parse() {
            Proof::Message(message)
        } else if text.starts_with("https://") {
            Proof::Link(text.to_owned())
        } else {
            Proof::File(PathBuf::from(text))
        })
    }
}

impl fmt::Display for Proof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Proof::Request(request) => request.fmt(f),
            Proof::Decision(decision) => decision.fmt(f),
            Proof::Message(message) => message.fmt(f),
            Proof::Link(link) => f.write_str(link),
            Proof::File(file) => file.display().fmt(f),
        }
    }
}

/// What a member says of a row that is done.
#[derive(Clone, Copy, Debug, Default)]
pub struct Done<'a> {
    /// What it leaves beside its merged pull requests.
    pub results: &'a [Proof],
    /// What was seen of it live.
    pub seen: Option<&'a LiveLook>,
    /// How the sentences of its text stand.
    pub parts: &'a [Part],
    /// What it says of what went wrong.
    pub met: &'a [MetAnswer],
    /// The machine's runs; none where nobody keeps them.
    pub runs: Option<&'a dyn TellsRuns>,
}

/// How a row ends.
#[derive(Clone, Copy, Debug)]
pub enum How<'a> {
    /// Its work is in.
    Done(Done<'a>),
    /// Its lead gives it up, for this reason.
    Dropped(&'a str),
}

/// How a row ends, as it is written.
pub(crate) struct RowEnd<'e> {
    /// The row.
    pub(crate) row: Row,
    /// The name of who ends it.
    pub(crate) by: &'e str,
    /// What the task's log keeps of it.
    pub(crate) finished: Finished,
    /// Whether its merges end it, which each of its owners hears; else who ends it alone reads what is asked.
    pub(crate) merged: bool,
    /// What the rows waited for before.
    pub(crate) before: &'e Waits,
    /// The open questions, read before the write.
    pub(crate) questions: TaskQuestions,
}

/// A row that ended.
#[derive(Debug)]
pub struct Closed {
    /// Its task, with the end recorded.
    pub task: Task,
    /// The row as it reads now.
    pub row: Row,
    /// The plan before and after.
    pub planned: Planned,
    /// What it leaves.
    pub results: Vec<String>,
    /// How each sentence of its text stands.
    pub parts: Vec<PartEnd>,
    /// The other rows of its owner that its merged pull requests are for and that nothing holds open.
    pub beside: Vec<Row>,
    /// The rows that can start now it is done, each with its task; of a dropped row those that waited for it, and wait
    /// on.
    pub others: Vec<(String, Row)>,
    /// The open pull requests its text names and its owner did not link.
    pub named: Vec<PullRequestRef>,
    /// The open questions read before the write, kept for post-finish checks.
    pub questions: TaskQuestions,
    /// What each member hears whose row it is; nobody hears of one that was given up.
    pub ended: Vec<Ended>,
}

/// What `co finish` came to.
#[derive(Debug)]
pub enum Finish {
    /// The row ended.
    Closed(Box<Closed>),
    /// It was over: nothing is written.
    Over {
        /// The row.
        row: Box<Row>,
        /// When it ended and by whom, where its task's log says so.
        at: Option<(At, String)>,
    },
}

impl fmt::Display for Finish {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Finish::Closed(closed) => closed.fmt(f),
            Finish::Over { row, at } => {
                let state = row.state.as_deref().unwrap_or_default();
                write!(f, "row {} was over already: {state}", row.id())?;
                match at {
                    Some((at, by)) => writeln!(f, ", since {at}, by {by}."),
                    None => f.write_str(".\n"),
                }
            }
        }
    }
}

impl fmt::Display for Closed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (task, row) = (&self.task.id, self.row.id());
        let others: Vec<String> = self
            .others
            .iter()
            .map(|(task, row)| format!("{task} {}", row.id()))
            .collect();
        if self.results.is_empty() {
            writeln!(f, "{task}: row {row} is given up.")?;
            if !others.is_empty() {
                writeln!(
                    f,
                    "These wait for it still, and the lead of each hears so: {}.",
                    others.join(", ")
                )?;
            }
            return Ok(());
        }
        writeln!(
            f,
            "{task}: row {row} is done. It leaves {}.",
            self.results.join(", ")
        )?;
        for PartEnd { says, row } in &self.parts {
            if let Some(row) = row {
                writeln!(f, "Row {row} has now: {says}")?;
            }
        }
        for row in &self.beside {
            writeln!(
                f,
                "Its requests are for your row {0} too. Is that done? co finish {task} {0}",
                row.id()
            )?;
        }
        if !others.is_empty() {
            writeln!(
                f,
                "These can start now, and whose they are hears so: {}.",
                others.join(", ")
            )?;
        }
        for pr in &self.named {
            writeln!(
                f,
                "Its text names {pr}, open and linked by nobody in {task}: link it if it is yours."
            )?;
        }
        writeln!(
            f,
            "What was bad or slow? co gripe \"<one line>\" --lost 40m"
        )
    }
}

/// The rows of open tasks that `row` of `task` keeps, or kept, by what `before` and `after` its end is read.
struct Kept<'w> {
    task: &'w str,
    row: &'w Row,
    before: &'w Waits,
    after: &'w Waits,
}

impl Kept<'_> {
    /// Those that waited for it and wait for nothing now.
    fn opened(&self) -> Vec<(String, Row)> {
        self.waited(|task, row| self.after.wait(task, row).is_none())
    }

    /// Those that wait and would not, were it done.
    fn left(&self) -> Vec<(String, Row)> {
        self.waited(|task, row| self.after.wait(task, row).is_some())
    }

    fn waited(&self, now: impl Fn(&str, &Row) -> bool) -> Vec<(String, Row)> {
        let names = |task: &str, row: &Row| {
            let needed = self.before.needed(task, row);
            let ended = Some((self.task, self.row.id()));
            needed.iter().any(|one| one.need.row(task) == ended)
        };
        let rows = self
            .before
            .tasks()
            .flat_map(|(task, rows)| rows.iter().map(move |row| (task, row)));
        rows.filter(|(_, row)| row.open())
            .filter(|(task, row)| {
                names(task, row)
                    && matches!(self.before.wait(task, row), Some(Wait::For(_)))
            })
            .filter(|(task, row)| now(task, row))
            .map(|(task, row)| (task.to_owned(), row.clone()))
            .collect()
    }
}

/// The pull requests of a task that may be a row's: those linked for it or that it joined, and those its owner linked for
/// no row.
pub(crate) struct Requests<'t> {
    pub(crate) task: &'t Task,
    pub(crate) row: &'t Row,
    /// The owner's member id.
    pub(crate) owner: &'t str,
}

impl<'t> Requests<'t> {
    /// Whether `pr` was linked for the row's work; none where its owner linked it and it names no row.
    fn own(&self, pr: &impl NamesChange) -> Option<bool> {
        let owners = self.task.prs.get(pr).is_some_and(|by| by == self.owner);
        let rows = self.task.rows_of(pr, Of::Work);
        match owners && self.task.names_no_row(pr) {
            true => None,
            false => Some(rows.iter().any(|row| row == self.row.id())),
        }
    }

    /// Those the store has as open, less those that name no row where `rowless` is false. One that somebody outside the
    /// company opened holds a row only where it is linked for it: the owner linked it to review it.
    pub(crate) fn open(&self, rowless: bool) -> impl Iterator<Item = &'t PullRequestRef> {
        self.task.awaited_prs().filter(move |pr| {
            let rowless = rowless && self.task.self_reviewer(*pr) == Some(self.owner);
            self.own(*pr).unwrap_or(rowless)
        })
    }

    /// Those merged, less those that an earlier end of the row left, or of any row where they name none. Of its owner's
    /// that name no row, those linked since the row was taken and those its text names: nothing says that another is
    /// this row's.
    fn merged(&self, states: &States) -> Vec<PullRequestRef> {
        let since = self.task.take_of(self.row).map(|take| take.at);
        let named: BTreeSet<PullRequestRef> =
            PullRequestRef::linked(&self.row.line).collect();
        let ends = self
            .task
            .events
            .iter()
            .filter_map(|event| match &event.body {
                Body::Finished(finished) => Some(finished),
                _ => None,
            });
        let left: BTreeSet<(&str, bool)> = ends
            .flat_map(|end| {
                let this = end.row == self.row.id();
                end.results
                    .iter()
                    .map(move |result| (result.as_str(), this))
            })
            .collect();
        let mut found: Vec<PullRequestRef> = Vec::new();
        for event in &self.task.events {
            let pr = match &event.body {
                Body::PrJoined(joined) => joined.url.of(self.task).link(),
                body => self.task.links(body),
            };
            let Some(pr) = pr else {
                continue;
            };
            let taken =
                || since.is_some_and(|since| event.at >= since) || named.contains(pr);
            let (own, link) = (self.own(pr), pr.to_string());
            let earlier = left.contains(&(link.as_str(), true))
                || own.is_none() && left.contains(&(link.as_str(), false));
            let own = own.unwrap_or_else(taken) && !earlier;
            if own && states.of(pr) == Some(PrState::Merged) && !found.contains(pr) {
                found.push(pr.clone());
            }
        }
        found
    }
}

/// How pull requests stand: as any task's log has them settled, else as GitHub said.
struct States {
    settled: Vec<(PullRequestRef, PrState)>,
}

impl States {
    fn read(
        tasks: &[Arc<Task>],
        github: Option<&impl GitHub>,
        asked: impl IntoIterator<Item = PullRequestRef>,
    ) -> Result<States, CompanyError> {
        let mut settled = Vec::new();
        let mut unknown = Vec::new();
        for pr in asked.into_iter().collect::<BTreeSet<_>>() {
            match tasks.iter().find_map(|task| task.settled.get(&pr)) {
                Some(recorded) => settled.push((pr, recorded.body.state)),
                None => unknown.push(pr),
            }
        }
        if let Some(github) = github.filter(|_| !unknown.is_empty()) {
            let read = github.pr_states(&unknown)?.whole()?;
            settled.extend(unknown.into_iter().filter_map(|pr| {
                let state = *read.get(&pr)?;
                Some((pr, state))
            }));
        }
        Ok(States { settled })
    }

    fn of(&self, pr: &PullRequestRef) -> Option<PrState> {
        self.settled
            .iter()
            .find(|(one, _)| one == pr)
            .map(|(_, state)| *state)
    }

    fn is_open(&self, pr: &PullRequestRef) -> bool {
        !matches!(self.of(pr), Some(PrState::Merged | PrState::Closed))
    }
}

/// A member who owns a row: one of the task's, or of the staff, whom a plan may name without an assignment.
#[derive(Clone, Copy)]
struct Owner<'a> {
    /// Its member id.
    id: &'a str,
    name: &'a str,
}

/// A row about to end, with what tells whether it can.
#[derive(Clone, Copy)]
pub(crate) struct Ending<'a> {
    task: &'a Task,
    row: &'a Row,
    /// Its owner; none where its owner cell names no member of the task or the staff.
    owner: Option<Owner<'a>>,
    states: &'a States,
    plans: &'a Waits,
    /// The tasks whose plans those are.
    tasks: &'a [Arc<Task>],
}

impl Ending<'_> {
    /// Whether its owner has another row of the task to do.
    fn another(&self) -> bool {
        self.plans.rows(&self.task.id).iter().any(|other| {
            other.open()
                && other.line != self.row.line
                && self.owner.is_some_and(|owner| other.owned_by(owner.name))
        })
    }

    /// The pull requests to settle first: those its state names, those linked for it, and those its owner linked for no
    /// row, but where `named` says what the row leaves and they may belong to another row.
    fn open(&self, requests: &Requests<'_>, named: bool) -> Vec<PullRequestRef> {
        let mut open: Vec<PullRequestRef> = Vec::new();
        let in_state =
            PullRequestRef::linked(self.row.state.as_deref().unwrap_or_default());
        let theirs = requests.open(!named || !self.another()).cloned();
        for pr in in_state.chain(theirs) {
            if self.states.is_open(&pr) && !open.contains(&pr) {
                open.push(pr);
            }
        }
        open
    }

    /// What it leaves: what `proofs` names, else its owner's merged pull requests. Refused while something is missing.
    fn results(&self, proofs: &[Proof]) -> Result<Vec<String>, Refusal> {
        let (id, row) = (&self.task.id, self.row.id());
        let requests = Requests {
            task: self.task,
            row: self.row,
            owner: self.owner.map_or("", |owner| owner.id),
        };
        let open = self.open(&requests, !proofs.is_empty());
        if !open.is_empty() {
            let or = match self.another() && proofs.is_empty() {
                true => {
                    format!(
                        "\nOne that belongs to another row of yours there may stay: say so with `co pr link {id} <link> \
                         --row <row>`."
                    )
                }
                false => String::new(),
            };
            let open = open_first(id, row, &open);
            return Err(Refusal::new(format!("{open}{or}")));
        }
        let results: Vec<String> = match proofs.is_empty() {
            true => {
                let merged = requests.merged(self.states);
                merged.iter().map(ToString::to_string).collect()
            }
            false => proofs.iter().map(ToString::to_string).collect(),
        };
        if results.is_empty() {
            return Err(Refusal::new(format!(
                "nothing shows what row {row} of {id} leaves: no merged pull request is linked for it, and none of its \
                 owner's is named in it or was linked since it was taken. Name it: --result <link, file, M-id or P-id>."
            )));
        }
        Ok(results)
    }

    /// The other open rows of its owner that a merged pull request linked for it is for too. One that waits, or has
    /// another pull request open, is none.
    fn beside(&self) -> Vec<Row> {
        let Some(owner) = self.owner else {
            return Vec::new();
        };
        let mut shared: BTreeSet<&str> = BTreeSet::new();
        for pr in self.task.requests_of(self.row.id(), Of::Work) {
            let state = self.task.shown_by(pr).and_then(|pr| self.states.of(pr));
            if state == Some(PrState::Merged) {
                shared.extend(self.task.rows_of(pr, Of::Work).iter().map(String::as_str));
            }
        }
        let rows = self.plans.rows(&self.task.id).iter();
        let others = rows.filter(|other| {
            shared.contains(other.id())
                && other.id() != self.row.id()
                && other.open()
                && other.state.is_some()
                && other.owned_by(owner.name)
                && self.plans.wait(&self.task.id, other).is_none()
        });
        others
            .filter(|other| {
                Ending {
                    row: other,
                    ..*self
                }
                .results(&[])
                .is_ok()
            })
            .cloned()
            .collect()
    }
}

/// Why `row` of `task` does not end yet: its requests `open`, one a line.
pub(crate) fn open_first(task: &str, row: &str, open: &[PullRequestRef]) -> String {
    let open: String = open.iter().map(|pr| format!("\n- {pr}")).collect();
    format!(
        "row {row} of {task} has open pull requests. Each is merged or closed first:{open}"
    )
}

impl Company<'_> {
    /// Ends the row of the task's plan that `named` gives by the first words of its label, for a member it names as an
    /// owner, or for the task's team lead or manager, who alone gives one up: its state reads `done` or `dropped`, and
    /// the task records what it leaves, in one write.
    ///
    /// A row is done once each pull request linked for it, and each its owner linked for no row, is merged or closed, and
    /// it leaves something: a merged one linked for it, one for no row that its owner linked since the take or that the
    /// row names, or what [`How::Done`] names. An owner with another row there may have one for no row open for that, so
    /// then a named result is enough. A row that is over is left as it is.
    ///
    /// A row that changes a program says what was seen of it live, and each sentence of the row's text is done or has
    /// another open row; else the end is refused, with the command to send.
    pub fn finish(
        &mut self,
        task_id: &TaskId,
        named: &str,
        how: How<'_>,
        github: Option<&impl GitHub>,
    ) -> Result<Finish, CompanyError> {
        let words: Vec<&str> = named.split_whitespace().collect();
        let store = self.store;
        let task = store.load(task_id.as_str())?;
        let row = Company::one_row(task_id, &*store.plan(&task.id)?, &words)?;
        let linked = task.linked_prs().chain(task.joined_prs()).cloned();
        let given = match how {
            How::Done(done) => done.results,
            How::Dropped(_) => &[],
        };
        let given = given.iter().filter_map(|proof| match proof {
            Proof::Request(pr) => Some(pr.clone()),
            _ => None,
        });
        let asked = linked.chain(PullRequestRef::linked(&row.line)).chain(given);
        // A row given up is asked for no proof, so it ends while GitHub is silent too.
        let (states, told) = match row.ended() {
            true => (
                States {
                    settled: Vec::new(),
                },
                TaskQuestions::default(),
            ),
            false => {
                let tasks = store.tasks()?.tasks;
                let states = match how {
                    How::Done(_) => States::read(&tasks, github, asked)?,
                    How::Dropped(_) => States {
                        settled: Vec::new(),
                    },
                };
                (states, self.questions_of(&tasks)?)
            }
        };
        // The queue's files are read before the store is locked.
        let runs = match how {
            How::Done(done) if !row.ended() => self.runs(&task, &row, done)?,
            How::Done(_) | How::Dropped(_) => RowRuns::default(),
        };
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let staff = self.staff()?;
            let row = Company::one_row(task_id, &*write.plan(&task.id)?, &words)?;
            let owner = self.owner_ended(&task, &staff, &row, how)?;
            if row.ended() {
                let at = task.events.iter().rev().find_map(|event| match &event.body {
                    Body::Finished(finished) if finished.row == row.id() => {
                        let by = task.member_id(&event.session);
                        Some((event.at, task.name_of(by, &staff).to_owned()))
                    }
                    _ => None,
                });
                return Ok(Finish::Over { row: Box::new(row), at });
            }
            if row.state.is_none() {
                return Err(Refusal::new(format!(
                    "the table of row {} in {task_id}'s plan.md has no `state` column, so nothing can say it is over: \
                     ask the {:#} to add one with co plan.",
                    row.id(),
                    called(TEAM_LEAD)
                ))
                .into());
            }
            let tasks = write.tasks()?.tasks;
            let word = OrderWords::read(self.config.routing.asks_word, self.build, write, write.now())?;
            let before = Waits::of(&tasks, |id| write.plan(id), &told, &word)?;
            let own = task.member_of(&self.session).unwrap_or(&self.session.id);
            let by = task.name_of(own, &staff).to_owned();
            let (results, dropped, parts, beside, met) = match how {
                How::Done(done) => {
                    for proof in done.results {
                        self.holds(proof, &states)?;
                    }
                    let ending = Ending {
                        task: &task,
                        row: &row,
                        owner,
                        states: &states,
                        plans: &before,
                        tasks: &tasks,
                    };
                    let results = ending.results(done.results)?;
                    let whole = ending.whole(done)?;
                    let asked = Asked::of(self.met(&ending, &results, &runs.red, write.now()), done.met)?;
                    ending.told(done, &results, &whole, &asked)?;
                    let met = {
                        let waits = format!("row {} of {task_id} does not end yet.", row.id());
                        let speaker = Speaker {
                            by: &by,
                            row: Some(Subtask {
                                task: task_id.clone(),
                                row: row.id().to_owned(),
                            }),
                            tasks: &tasks,
                            waits: &waits,
                        };
                        self.said(write, &speaker, asked)?
                    };
                    self.count_waits(write, runs.waited)?;
                    (results, None, whole.parts, ending.beside(), met)
                }
                How::Dropped(because) => {
                    if because.trim().is_empty() {
                        return Err(Refusal::new("a row is given up for a reason: --because \"<why>\"").into());
                    }
                    (
                        Vec::new(),
                        Some(because.trim().to_owned()),
                        Vec::new(),
                        Vec::new(),
                        Vec::new(),
                    )
                }
            };
            let seen = match how {
                How::Done(done) => done.seen.map(ToString::to_string),
                How::Dropped(_) => None,
            };
            for text in results.iter().chain(&dropped).chain(&seen) {
                self.clean(text)?;
            }
            let finished = Finished {
                row: row.id().to_owned(),
                results,
                dropped,
                seen,
                parts,
                met,
                beside: None,
                asked: Vec::new(),
            };
            let end = RowEnd {
                row,
                by: &by,
                finished,
                merged: false,
                before: &before,
                questions: told.clone(),
            };
            let mut closed = self.end_row(write, task_id, end)?;
            closed.beside = beside;
            let own: BTreeSet<&PullRequestRef> =
                closed.task.linked_prs().chain(closed.task.joined_prs()).collect();
            let mut named: Vec<PullRequestRef> = Vec::new();
            for pr in PullRequestRef::linked(&closed.row.line) {
                if states.of(&pr) == Some(PrState::Open) && !own.contains(&pr) && !named.contains(&pr) {
                    named.push(pr);
                }
            }
            closed.named = named;
            Ok(Finish::Closed(Box::new(closed)))
        })
    }

    /// Writes that a row is over, `end`, into the plan and the task's log, and tells which others that opens.
    pub(crate) fn end_row(
        &mut self,
        write: &mut Write<'_>,
        task_id: &TaskId,
        end: RowEnd<'_>,
    ) -> Result<Closed, CompanyError> {
        let RowEnd {
            row,
            by,
            mut finished,
            merged,
            before,
            questions,
        } = end;
        let given_up = finished.dropped.is_some();
        let state = if given_up { "dropped" } else { "done" };
        let (held, now) = self.write_state(write, task_id, &row, state)?;
        self.end_built(write, task_id, by, (&held, &now))?;
        let planned = Planned {
            file: HandFile::Plan,
            before: held,
            after: now,
            took_over: None,
            owes: Vec::new(),
            lost: Vec::new(),
            audits: Vec::new(),
            worded: Vec::new(),
            differs: Vec::new(),
        };
        let of = Subtask {
            task: task_id.clone(),
            row: row.id().to_owned(),
        };
        let told = write.load(task_id.as_str())?;
        let taken = told.take_of(&row).map(|take| take.at);
        let ended = self.asks_at_end(&told, (of, taken), merged, &planned)?;
        finished.asked = ended.iter().filter_map(Ended::asked).collect();
        let (results, parts) = (finished.results.clone(), finished.parts.clone());
        let task = self.append(write, task_id.as_str(), finished.into(), None)?;
        self.print_decisions(write, task_id.as_str())?;
        let word = OrderWords::read(
            self.config.routing.asks_word,
            self.build,
            write,
            write.now(),
        )?;
        let after = Waits::of(
            &write.tasks()?.tasks,
            |id| write.plan(id),
            &questions,
            &word,
        )?;
        let kept = Kept {
            task: task_id.as_str(),
            row: &row,
            before,
            after: &after,
        };
        let others = if given_up { kept.left() } else { kept.opened() };
        Ok(Closed {
            planned,
            task,
            row,
            results,
            parts,
            beside: Vec::new(),
            others,
            named: Vec::new(),
            questions,
            ended,
        })
    }

    /// What each member hears whose row `of` of `task`, last taken at `taken`, ended, as `planned` has it, by its merges where
    /// `merged` says so. Those for whom `[row_end]` is on are asked in their way, once for each row, where the question reaches them.
    fn asks_at_end(
        &self,
        task: &Task,
        (of, taken): (Subtask, Option<At>),
        merged: bool,
        planned: &Planned,
    ) -> Result<Vec<Ended>, CompanyError> {
        let roster = self.staff()?;
        let mut ended = planned.ended(&roster);
        // A row ends whatever the settings are.
        let asks = RowEndToml::of(self.build).unwrap_or_else(|error| {
            tracing::warn!(%error, "whom the end of a row asks is not known, so its members read the line on a note");
            RowEndToml::default()
        });
        let own = self.member_of(task, &roster).unwrap_or(&self.session.id);
        let asked_before = task.events.iter().any(|event| {
            matches!(&event.body, Body::Finished(end) if end.row == of.row && !end.asked.is_empty())
        });
        for one in &mut ended {
            let member = roster.by_session(&one.member);
            let way = member.and_then(|it| asks.way(&it.name));
            let Some(way) = way.filter(|_| merged || one.member == own) else {
                continue;
            };
            one.question = match way {
                _ if asked_before => Question::Nothing,
                AsksBy::Sentence => Question::Sentence(of.clone()),
                AsksBy::Drafts => {
                    let summary = task.summaries.get(&of.row);
                    // Another chat that was lent the conversation may have written it. One from before the take tells of other work.
                    let own = summary.filter(|summary| {
                        summary.by == one.member
                            || taken.is_some_and(|taken| summary.at >= taken)
                    });
                    match own.map(|summary| summary.tried()).unwrap_or_default() {
                        none if none.is_empty() => Question::Nothing,
                        drafts => Question::Drafts(of.clone(), drafts),
                    }
                }
            };
        }
        Ok(ended)
    }

    /// Writes `state` into the plan's cell of `row`. Answers the plan before and after.
    pub(crate) fn write_state(
        &self,
        write: &mut Write<'_>,
        task: &TaskId,
        row: &Row,
        state: &str,
    ) -> Result<(String, String), CompanyError> {
        self.replaces_plan(write, task, |plan| Ok(plan.with_state(row, state)))
    }

    /// Writes what `over` makes of the plan of `task`, which reads as `co plan` last wrote it. Answers the plan before and after.
    pub(crate) fn replaces_plan(
        &self,
        write: &mut Write<'_>,
        task: &TaskId,
        over: impl Fn(&Plan) -> Result<String, CompanyError>,
    ) -> Result<(String, String), CompanyError> {
        let last = LastPlanned::of(self.store, task.as_str())?;
        let file = HandFile::Plan;
        let over = |text: &str| match last.refusal(text) {
            Some(refusal) => Err(CompanyError::from(refusal)),
            None => over(&Plan::from(text)),
        };
        write.replace(task.as_str(), file.file(), over, file.name())
    }

    /// The runs of this session's member for `row` of `task` since it was taken; none where nobody took it.
    fn runs(
        &self,
        task: &Task,
        row: &Row,
        done: Done<'_>,
    ) -> Result<RowRuns, CompanyError> {
        let (Some(runs), Some(take)) = (done.runs, task.take_of(row)) else {
            return Ok(RowRuns::default());
        };
        let staff = self.staff()?;
        let own = self.member_of(task, &staff).unwrap_or(&self.session.id);
        let since = Timestamp::from(take.at);
        let last = task.events.iter().rev().find(|event| {
            matches!(&event.body, Body::Finished(end) if end.row != row.id()
                && task.ended_for(event, &end.row) == own)
        });
        Ok(runs.runs(RunsOf {
            owner: task.name_of(own, &staff),
            task: &task.id,
            row: row.id(),
            since,
            rowless_since: last.map_or(since, |end| since.max(end.at.into())),
        }))
    }

    /// What went wrong on the way to `results`, by the reviews and the `red` runs. Nothing where another than the row's
    /// owner ends it, who can't say why.
    fn met(
        &self,
        ending: &Ending<'_>,
        results: &[String],
        red: &[RedRun],
        now: Timestamp,
    ) -> Vec<Met> {
        let own = ending
            .task
            .member_of(&self.session)
            .unwrap_or(&self.session.id);
        if ending.owner.is_none_or(|owner| owner.id != own) {
            return Vec::new();
        }
        let prs: Vec<PullRequestRef> = results
            .iter()
            .filter_map(|result| result.parse().ok())
            .collect();
        // The command goes into the task's log, which is pushed.
        let secret = |command: &str| self.config.approvals.secret(command).is_some();
        let work = Work {
            task: ending.task,
            owner: own,
            prs: &prs,
            red,
            now,
        };
        let mut met = work.met();
        for Met { what, .. } in &mut met {
            if let What::Again { command, .. } = what
                && secret(command)
            {
                *command = "a command that holds a credential".to_owned();
            }
        }
        met
    }

    /// The one row of `plan` that `words` name.
    pub(crate) fn one_row(
        task_id: &TaskId,
        plan: &Plan,
        words: &[&str],
    ) -> Result<Row, Refusal> {
        <[Row; 1]>::try_from(plan.named(words))
            .map(|[row]| row)
            .map_err(|found| task_id.not_one(words, &found))
    }

    /// The member who owns `row` of `task`, none where its owner cell names no member; refused where this
    /// session may not end the row so.
    fn owner_ended<'t>(
        &self,
        task: &'t Task,
        staff: &'t Roster,
        row: &Row,
        how: How<'_>,
    ) -> Result<Option<Owner<'t>>, CompanyError> {
        if !task.open() {
            return Err(Refusal::new(format!(
                "{} is closed; its rows stay as they are.",
                task.id
            ))
            .into());
        }
        let in_task = task.names.iter().map(|(id, name)| Owner { id, name });
        let on_staff = staff.members().iter().map(|member| Owner {
            id: &member.session,
            name: &member.name,
        });
        let mut owners = in_task.chain(on_staff).filter(|one| row.owned_by(one.name));
        let own = self.member_of(task, staff).unwrap_or(&self.session.id);
        let mine = owners.clone().find(|one| one.id == own);
        let leads = self.leads(task, staff);
        match how {
            How::Done(_) if mine.is_some() => Ok(mine),
            _ if leads => {
                let first = row.first_owner(owners.clone().map(|one| one.name));
                Ok(first.and_then(|first| owners.find(|one| one.name == first)))
            }
            How::Done(_) => Err(Refusal::new(format!(
                "row {} of {} is ended by its owner or the {:#}: its owner cell reads '{}'.",
                row.id(),
                task.id,
                called(TEAM_LEAD),
                row.owner
            ))
            .into()),
            How::Dropped(_) => Err(Refusal::new(format!(
                "only the {:#} or the {:#} of {} gives a row up; tell them why it should be.",
                called(TEAM_LEAD),
                called(MANAGER),
                task.id
            ))
            .into()),
        }
    }

    /// Refuses a proof that shows no end: a pull request not merged, a file that is not there or a decision nobody took.
    fn holds(&self, proof: &Proof, states: &States) -> Result<(), CompanyError> {
        let refused = match proof {
            Proof::Request(pr) => match states.of(pr) {
                Some(PrState::Merged) => return Ok(()),
                Some(PrState::Closed) => format!(
                    "{pr} was closed without a merge: name what came in its place."
                ),
                Some(PrState::Open) => format!("{pr} is not merged."),
                None => format!(
                    "GitHub does not say how {pr} stands, so it shows nothing yet."
                ),
            },
            Proof::File(file) if !file.is_file() => {
                format!("no file stands at {}.", file.display())
            }
            Proof::Decision(id) => {
                if Ledger::of(self.store.as_ref())?.recorded(*id).is_some() {
                    return Ok(());
                }
                format!("no decision {id} is recorded.")
            }
            Proof::File(_) | Proof::Message(_) | Proof::Link(_) => return Ok(()),
        };
        Err(Refusal::new(refused).into())
    }
}
