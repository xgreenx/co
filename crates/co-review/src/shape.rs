//! `shape.toml`: the one question that a fresh architect gets about the design of each new feature, once on its shape in
//! words and once on the code of its first request. Its answer is a proposal: the row's owner says what becomes of it.

use std::{
    collections::BTreeMap,
    fmt::{
        self,
        Write as _,
    },
    time::Duration,
};

use co_core::{
    Build,
    ConfigError,
    PullRequestRef,
    Refusal,
    ShapeAsked,
    ShapeSettled,
    TaskId,
};
use co_ledger::{
    Projects,
    decisions::{
        Ledger,
        Level,
        Moment,
        RowName,
    },
};
use co_store::{
    Points,
    Row,
    order::Subtask,
    stamp::UtcDay as _,
    store::ReadStore,
    task::{
        ShapeTold,
        Task,
        Tasks as _,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::Deserialize;

use crate::company::{
    Company,
    CompanyError,
};

/// The settings' name in the build folder.
const SHAPE: &str = "shape.toml";
/// What an answer without another object proves, below each.
const NO_PROOF: &str = "\"none\" is no proof that a shape is good: the question found the better one in about half of the cases \
                        that it was tried on.";

/// `shape.toml`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeToml {
    /// From how many points on a row is a new feature.
    points: Points,
    /// How hard the architect thinks, in claude's word.
    pub effort: String,
    /// The seconds it has.
    seconds: u64,
    /// The most one answer may cost, in dollars at list price.
    pub dollars: f64,
    /// What is asked about a shape in words, before the code.
    words: Asking,
    /// What is asked about the code of a request.
    code: Asking,
}

/// What an architect is asked at one moment.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asking {
    /// The one question.
    question: String,
    /// How it answers.
    tail: String,
}

impl ShapeToml {
    /// The settings in `build`; none where they hold no such file, and nothing is asked then.
    pub fn of(build: &Build) -> Result<Option<ShapeToml>, ConfigError> {
        build.read_if_there(SHAPE)
    }

    /// How long the architect has.
    pub fn within(&self) -> Duration {
        Duration::from_secs(self.seconds)
    }

    /// Whether `row` is a new feature.
    fn counts(&self, row: &Row) -> bool {
        row.points.is_some_and(|points| points >= self.points)
    }
}

/// What the architect looks at.
#[derive(Clone, Copy, Debug)]
pub enum Looked<'a> {
    /// A shape in words, before the code.
    Words(&'a str),
    /// The code of a request, whose files these are.
    Code {
        /// The request.
        pr: &'a PullRequestRef,
        /// The files it changes.
        files: &'a [String],
    },
}

impl<'a> Looked<'a> {
    fn pr(self) -> Option<&'a PullRequestRef> {
        match self {
            Looked::Words(_) => None,
            Looked::Code { pr, .. } => Some(pr),
        }
    }
}

/// A question that may go out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Posed {
    /// The row's id.
    pub row: String,
    /// All that the architect is told and asked.
    pub text: String,
}

/// An answer, as whoever has the row reads it.
pub struct Told<'a> {
    /// The task.
    pub task: &'a TaskId,
    /// The question's answer.
    pub asked: &'a ShapeAsked,
}

impl fmt::Display for Told<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Told { task, asked } = self;
        let ShapeAsked {
            row,
            answer,
            seconds,
            ..
        } = asked;
        let Some(answer) = answer else {
            return writeln!(
                f,
                "No answer about {task}/{row} came in {seconds} s. That says nothing about the shape: ask again."
            );
        };
        let answer = answer.trim();
        match asked.proposes() {
            Some(object) => writeln!(
                f,
                "**Another main object for {task}/{row}:** {object}\n\n{answer}\n\nIt is a proposal and holds up nothing. Say \
                 what becomes of it: `co shape taken {task} {row}`, or `co shape not {task} {row} \"<why>\"`."
            ),
            None => writeln!(
                f,
                "**No other main object for {task}/{row}.** {NO_PROOF}\n\n{answer}"
            ),
        }
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The question about the design of the row that `named` gives, as the architect gets it. Refused for anybody but the
    /// row's owner, for a row that nobody wrote in plain words, and a second time at one moment.
    pub fn pose(
        &self,
        settings: &ShapeToml,
        task_id: &TaskId,
        named: &str,
        looked: Looked<'_>,
    ) -> Result<Posed, CompanyError> {
        let store = self.store.as_ref();
        let task = store.load(task_id.as_str())?;
        let row = self.own_row(&task, task_id, named)?;
        if let Some(pr) = looked.pr()
            && !task.rows_of(pr).iter().any(|one| one == row.id())
        {
            return Err(Refusal::new(format!("{pr} is not for row {}.", row.id())).into());
        }
        if let Some(told) = task.shape(row.id(), looked.pr()) {
            return Err(Refusal::new(format!(
                "row {} of {task_id} had its question at {}: it is asked once.",
                row.id(),
                told.at
            ))
            .into());
        }
        let Some(plain) = &row.plain else {
            return Err(Refusal::new(format!(
                "row {} of {task_id} does not say in plain words what it gives, and the architect gets nothing else of it.",
                row.id()
            ))
            .into());
        };
        let mut text = String::from(
            "What this is for, in plain words. Every shape may still change.\n",
        );
        for (heading, cell) in plain.cells() {
            let _ = writeln!(text, "- {heading}: {cell}");
        }
        let accepted = self.accepted(&task, &row, looked)?;
        if !accepted.is_empty() {
            text.push_str("\nDecided already, so propose nothing against it:\n");
            for line in accepted {
                let _ = writeln!(text, "- {line}");
            }
        }
        let asking = match looked {
            Looked::Words(shape) => {
                let _ = write!(
                    text,
                    "\nThe shape, which nobody has built yet:\n\n{}\n\nThe folder holds the whole repository as it is today, \
                     without this shape.\n",
                    shape.trim()
                );
                if !row.files.is_empty() {
                    let _ = writeln!(text, "The shape is for: {}", row.files);
                }
                &settings.words
            }
            Looked::Code { files, .. } => {
                let _ = write!(
                    text,
                    "\nThe folder holds the whole repository. These files are under review:\n{}\n",
                    files.join("\n")
                );
                &settings.code
            }
        };
        let _ = write!(
            text,
            "\n{}\n\n{}\n",
            asking.question.trim(),
            asking.tail.trim()
        );
        Ok(Posed {
            row: row.id().to_owned(),
            text,
        })
    }

    /// The row of `task` that `named` gives, for the member that has it.
    fn own_row(
        &self,
        task: &Task,
        task_id: &TaskId,
        named: &str,
    ) -> Result<Row, CompanyError> {
        let words: Vec<&str> = named.split_whitespace().collect();
        let plan = self.store.as_ref().plan(&task.id)?;
        let row = Company::one_row(task_id, &plan, &words)?;
        let staff = self.staff()?;
        let own = self.member_of(task, &staff).unwrap_or(&self.session.id);
        let name = task.name_of(own, &staff);
        match row.owned_by(name) {
            true => Ok(row),
            false => Err(Refusal::new(format!(
                "only who has row {} of {task_id} asks about its shape.",
                row.id()
            ))
            .into()),
        }
    }

    /// What is decided of `row` already: the owner's decisions that name the row or a repository it changes, and each
    /// proposal about it that was not taken. Those for the whole task or wider are left out: they drown the question.
    fn accepted(
        &self,
        task: &Task,
        row: &Row,
        looked: Looked<'_>,
    ) -> Result<Vec<String>, CompanyError> {
        let store = self.store.as_ref();
        let projects = Projects::of(self.build)?;
        let ledger = Ledger::of(store)?;
        let moment = Moment::at(store, store.now().utc_day());
        let holding = ledger.holding(task, &projects, &moment);
        let own: Option<RowName> = row.id().parse().ok();
        let take = task.take_of(row);
        let changes = |repo: &str| match looked.pr() {
            Some(pr) => pr.repo.as_str() == repo,
            None => take.is_some_and(|take| take.repos.iter().any(|one| one == repo)),
        };
        let near = holding.own.iter().chain(&holding.wider).filter(|held| {
            match held.reach.level() {
                Level::Task { rows, .. } => {
                    own.as_ref().is_some_and(|own| rows.contains(own))
                }
                Level::Repository(repo) => changes(repo.as_str()),
                Level::Project(_) | Level::Company => false,
            }
        });
        let decided = near.map(|held| held.decision.settles.clone());
        let refused = task.shapes.iter().filter_map(|told| {
            let why = told.settled.as_ref()?.refused.as_ref()?;
            let object = told
                .asked
                .proposes()
                .filter(|_| told.asked.row == row.id())?;
            Some(format!("Not taken: {object}. Why: {why}"))
        });
        Ok(decided.chain(refused).collect())
    }

    /// What whoever takes `row` of `task` reads of its question, or whoever links `pr` for it; empty where nothing is
    /// asked, or it was asked already.
    pub fn asks_shape(
        &self,
        task_id: &TaskId,
        named: &[String],
        pr: Option<&PullRequestRef>,
    ) -> Result<String, CompanyError> {
        let Some(settings) = ShapeToml::of(self.build)? else {
            return Ok(String::new());
        };
        let store = self.store.as_ref();
        let task = store.load(task_id.as_str())?;
        let plan = store.plan(&task.id)?;
        let mut text = String::new();
        for row in named.iter().filter_map(|id| plan.unfinished_row(id)) {
            let id = row.id();
            // Only the first request of a row is a new shape.
            let first = pr.is_none_or(|pr| {
                let mut linked = task
                    .pr_rows
                    .iter()
                    .filter(|(_, rows)| rows.iter().any(|one| one == id));
                linked.next().is_some_and(|(first, _)| first == pr)
            });
            if !settings.counts(&row) || !first || task.shape(id, pr).is_some() {
                continue;
            }
            let (when, what) = match pr {
                None => (
                    "before its code",
                    "--body-file <its shape in words>".to_owned(),
                ),
                Some(pr) => ("now that it has a request", format!("--code {pr}")),
            };
            let _ = writeln!(
                text,
                "{task_id}/{id} is a new feature. Let a fresh architect look at its shape {when}: `co shape ask {task_id} {id} \
                 {what}`, from the clone. It takes two minutes, and its answer is a proposal."
            );
        }
        Ok(text)
    }
}

impl Company<'_> {
    /// Notes what came of the question about a row of `task_id`.
    pub fn note_shape(
        &mut self,
        task_id: &TaskId,
        asked: ShapeAsked,
    ) -> Result<(), CompanyError> {
        if let Some(answer) = &asked.answer {
            self.clean(answer)?;
        }
        let store = self.store;
        store.write(|write| {
            self.append(write, task_id.as_str(), asked.into(), None)?;
            Ok(())
        })
    }

    /// Notes what becomes of the newest answer about the row that `named` gives: taken, or `refused` for a reason. The
    /// owner of the row says it.
    pub fn settle_shape(
        &mut self,
        task_id: &TaskId,
        named: &str,
        refused: Option<&str>,
    ) -> Result<ShapeSettled, CompanyError> {
        let refused = refused
            .map(|why| Company::worded(why, "say why it is not taken."))
            .transpose()?;
        refused.map_or(Ok(()), |why| self.clean(why))?;
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let row = self.own_row(&task, task_id, named)?;
            let Some(told) = task.open_shape(row.id()) else {
                return Err(Refusal::new(format!(
                    "no answer about row {} of {task_id} waits for your word.",
                    row.id()
                ))
                .into());
            };
            let settled = ShapeSettled {
                row: row.id().to_owned(),
                pr: told.asked.pr.clone(),
                refused: refused.map(str::to_owned),
            };
            self.append(write, task_id.as_str(), settled.clone().into(), None)?;
            Ok(settled)
        })
    }
}

/// What came of the questions at one moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tallied {
    /// The answers that came.
    pub answers: usize,
    /// Those that propose another main object.
    pub proposals: usize,
    /// The proposals that were taken.
    pub taken: usize,
    /// Those that were not.
    pub refused: usize,
    /// The questions that got no answer in time.
    pub unanswered: usize,
    /// The seconds and the cents of all of them.
    pub spent: (u64, u64),
    /// The new features that were not asked about.
    pub missed: Vec<Subtask>,
}

/// What came of the questions in some days, the two moments apart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShapeCount {
    /// Over how many days.
    pub days: u16,
    /// Of the shapes in words.
    pub words: Tallied,
    /// Of the code of requests.
    pub code: Tallied,
    /// The rows that got another request after the answer about their code, for a look whether their shape changed all the
    /// same.
    pub again: Vec<Subtask>,
}

impl Tallied {
    /// `rows` on one line.
    fn listed(rows: &[Subtask]) -> String {
        let rows: Vec<String> = rows.iter().map(Subtask::to_string).collect();
        rows.join(", ")
    }

    /// Counts `told` in.
    fn adds(&mut self, told: &ShapeTold) {
        let ShapeAsked { seconds, cents, .. } = told.asked;
        self.spent.0 += seconds;
        self.spent.1 += cents;
        if told.asked.answer.is_none() {
            self.unanswered += 1;
            return;
        }
        self.answers += 1;
        if told.asked.proposes().is_none() {
            return;
        }
        self.proposals += 1;
        match &told.settled {
            None => {}
            Some(settled) if settled.refused.is_none() => self.taken += 1,
            Some(_) => self.refused += 1,
        }
    }
}

impl fmt::Display for Tallied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Tallied {
            answers,
            proposals,
            taken,
            refused,
            unanswered,
            spent: (seconds, cents),
            missed,
        } = self;
        let asked = answers + unanswered;
        writeln!(
            f,
            "{asked} asked, {unanswered} without an answer in time; {proposals} proposed another main object: {taken} taken, \
             {refused} not, {} without a word",
            proposals - taken - refused
        )?;
        if let Ok(asked @ 1..) = u64::try_from(asked) {
            writeln!(
                f,
                "  each took {} s and {} cents",
                seconds / asked,
                cents / asked
            )?;
        }
        match missed.is_empty() {
            true => Ok(()),
            false => writeln!(
                f,
                "  not asked, though new features: {}",
                Tallied::listed(missed)
            ),
        }
    }
}

impl fmt::Display for ShapeCount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ShapeCount {
            days,
            words,
            code,
            again,
        } = self;
        write!(
            f,
            "The last {days} days.\nBefore the code: {words}In the code of a request: {code}"
        )?;
        match again.is_empty() {
            true => Ok(()),
            false => writeln!(
                f,
                "Another request came after the answer, so look whether the shape changed all the same: {}",
                Tallied::listed(again)
            ),
        }
    }
}

impl ShapeCount {
    /// That of the last `days` in `store`, by the `settings`. A row counts as missed once it was taken after the first
    /// question of all.
    pub fn of(
        store: &ReadStore,
        settings: &ShapeToml,
        days: u16,
    ) -> Result<ShapeCount, CompanyError> {
        let listing = store.tasks()?;
        let since = store.now() - SignedDuration::from_hours(24 * i64::from(days));
        let asked = || listing.iter().flat_map(|task| &task.shapes);
        let first = asked().map(|told| Timestamp::from(told.at)).min();
        let mut count = ShapeCount {
            days,
            ..ShapeCount::default()
        };
        for told in asked().filter(|told| Timestamp::from(told.at) >= since) {
            let tallied = match told.asked.pr {
                None => &mut count.words,
                Some(_) => &mut count.code,
            };
            tallied.adds(told);
        }
        let Some(from) = first.map(|first| first.max(since)) else {
            return Ok(count);
        };
        for task in listing.iter() {
            let Ok(id) = task.id.parse::<TaskId>() else {
                continue;
            };
            let requests: BTreeMap<&str, Vec<&PullRequestRef>> = task
                .pr_rows
                .iter()
                .fold(BTreeMap::new(), |mut all, (pr, rows)| {
                    for row in rows {
                        all.entry(row.as_str()).or_default().push(pr);
                    }
                    all
                });
            if !task
                .row_takes
                .values()
                .any(|take| Timestamp::from(take.at) >= from)
            {
                continue;
            }
            for row in store.plan(&task.id)?.rows() {
                let taken = task
                    .take_of(&row)
                    .is_some_and(|take| Timestamp::from(take.at) >= from);
                if !taken || !settings.counts(&row) {
                    continue;
                }
                let subtask = Subtask {
                    task: id.clone(),
                    row: row.id().to_owned(),
                };
                if task.shape(row.id(), None).is_none() {
                    count.words.missed.push(subtask.clone());
                }
                if let Some(requests) = requests.get(row.id()) {
                    match requests
                        .iter()
                        .any(|pr| task.shape(row.id(), Some(pr)).is_some())
                    {
                        false => count.code.missed.push(subtask),
                        true if requests.len() > 1 => count.again.push(subtask),
                        true => {}
                    }
                }
            }
        }
        Ok(count)
    }
}
