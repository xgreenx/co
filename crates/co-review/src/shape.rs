//! `shape.toml`: the one question that an architect with an empty memory gets about each design that an architect reviews,
//! on its shape in words and on the code of its first request. Its answer is a proposal, which the reviewer judges.

use std::{
    fmt::{
        self,
        Write as _,
    },
    time::Duration,
};

use co_core::{
    ARCHITECT,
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
    Plain,
    Row,
    stamp::UtcDay as _,
    store::ReadStore,
    task::{
        Task,
        Tasks as _,
    },
};
use serde::Deserialize;

use crate::{
    company::{
        Company,
        CompanyError,
    },
    scope::{
        InScope,
        ScopeName,
        Scopes,
    },
};

/// The settings' name in the build folder.
const SHAPE: &str = "shape.toml";
/// What an answer takes, below each word that asks for one.
const TAKES: &str = "It takes two minutes, and its answer holds up nothing.";
/// What an answer without another object proves, below each.
const NO_PROOF: &str = "\"none\" is no proof that a shape is good: the question found the better one in about half of the cases \
                        that it was tried on.";

/// `shape.toml`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeToml {
    /// The scopes of a change that brings a design, as `scopes.toml` names them.
    scopes: Vec<ScopeName>,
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

    /// The first of its scopes that `scopes` does not hold: no change would stand in it.
    pub fn unknown(&self, scopes: Option<&Scopes>) -> Option<&ScopeName> {
        let holds = |name: &ScopeName| scopes.is_some_and(|scopes| scopes.holds(name));
        self.scopes.iter().find(|name| !holds(name))
    }

    /// How long the architect has.
    pub fn within(&self) -> Duration {
        Duration::from_secs(self.seconds)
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
    /// Whether nobody said yet what becomes of it.
    pub open: bool,
}

impl fmt::Display for Told<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Told { task, asked, open } = self;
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
            Some(object) => {
                writeln!(
                    f,
                    "**Another main object for {task}/{row}:** {object}\n\n{answer}\n"
                )?;
                match open {
                    true => writeln!(
                        f,
                        "It is a proposal and holds up nothing. Say what becomes of it: `co shape taken {task} {row}`, or `co \
                         shape not {task} {row} \"<why>\"`."
                    ),
                    false => Ok(()),
                }
            }
            None => writeln!(
                f,
                "**No other main object for {task}/{row}.** {NO_PROOF}\n\n{answer}"
            ),
        }
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The question about the design of the row that `named` gives, as the architect gets it. Refused for anybody but the
    /// row's owner and the architects, for a row that nobody wrote in plain words, and a second time at one moment.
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
        // A request may be for more rows than the one it is asked about.
        let beside = match looked.pr() {
            Some(pr) => {
                let named = task.rows_of(pr);
                let other = |one: &Row| {
                    one.id() != row.id() && named.iter().any(|name| name == one.id())
                };
                store
                    .plan(&task.id)?
                    .rows()
                    .into_iter()
                    .filter(other)
                    .collect()
            }
            None => Vec::new(),
        };
        let others = beside.iter().filter_map(|one| one.plain.as_ref());
        for (heading, cell) in [plain].into_iter().chain(others).flat_map(Plain::cells) {
            let _ = writeln!(text, "- {heading}: {cell}");
        }
        let mut accepted = self.accepted(&task, &row, looked)?;
        for one in &beside {
            for line in self.accepted(&task, one, looked)? {
                if !accepted.contains(&line) {
                    accepted.push(line);
                }
            }
        }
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

    /// The row of `task` that `named` gives, for the member that has it and for each architect.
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
        let architect = staff
            .by_session(&self.session.id)
            .is_some_and(|member| member.role == ARCHITECT);
        match architect || row.owned_by(name) {
            true => Ok(row),
            false => Err(Refusal::new(format!(
                "only who has row {} of {task_id}, or an architect, asks about its shape.",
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

    /// What whoever takes `row` of `task` reads of the question where an architect agrees the shape before its code; empty
    /// where none does, where nothing is asked, or where it was asked.
    pub fn asks_words(&self, task: &Task, row: &Row) -> Result<String, CompanyError> {
        let mut agree = task.route.iter().flat_map(|route| &route.agree);
        let asked = !agree.any(|role| role == ARCHITECT)
            || task.shape(row.id(), None).is_some()
            || ShapeToml::of(self.build)?.is_none();
        Ok(match asked {
            true => String::new(),
            false => format!(
                "Before its code an architect with an empty memory is asked one question about its shape: `co shape ask {} {} \
                 --body-file <the shape in words>`, by you or by whoever agrees it. {TAKES}\n",
                task.id,
                row.id()
            ),
        })
    }

    /// What a reviewer in `role` reads before the code of `pr`, which stands in `scopes`: an architect alone, of a change
    /// that brings a design. The answer about a row of it where one came, before its code or here, else how to ask. Empty
    /// for anybody else, and where an earlier request of the row was asked about.
    pub(crate) fn asks_code(
        &self,
        (task, pr): (&Task, &PullRequestRef),
        role: &str,
        scopes: &[InScope],
    ) -> Result<String, CompanyError> {
        let settings = ShapeToml::of(self.build)?.filter(|_| role == ARCHITECT);
        let Some(settings) = settings else {
            return Ok(String::new());
        };
        let task_id: TaskId = task.id.parse().map_err(Refusal::of)?;
        let rows = task.rows_of(pr);
        let told = rows.iter().filter_map(|row| task.newest_shape(row));
        if let Some(told) = told.max_by_key(|told| told.at) {
            let here = told.asked.pr.as_ref().is_none_or(|asked| asked == pr);
            let asked = Told {
                task: &task_id,
                asked: &told.asked,
                open: told.settled.is_none(),
            };
            return Ok(match here {
                true => format!("{asked}\n"),
                false => String::new(),
            });
        }
        let new = scopes
            .iter()
            .any(|one| settings.scopes.contains(&one.scope));
        Ok(match rows.first().filter(|_| new) {
            Some(row) => format!(
                "It brings a design. Ask one question about it first, in a clone at its head: `co shape ask {task_id} {row} \
                 --code {pr}`. An architect with an empty memory answers it, and you judge the answer. {TAKES}\n\n"
            ),
            None => String::new(),
        })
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
    /// owner of the row says it, or an architect.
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
