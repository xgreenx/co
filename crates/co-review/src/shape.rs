//! `shape.toml`: the one question that an architect with an empty memory gets about each design that an architect reviews,
//! on its shape in words and on the code of each request. Its answer is a proposal, which the reviewer judges.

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
    Repo,
    Sha,
    ShapeAsked,
    ShapeSettled,
    ShortSha as _,
    TaskId,
    WATCHER,
};
use co_github::FileDiff;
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
    Points,
    Row,
    stamp::UtcDay as _,
    store::ReadStore,
    task::{
        Of,
        ShapeTold,
        Take,
        Task,
        Tasks as _,
    },
};
use serde::Deserialize;

use crate::company::{
    Company,
    CompanyError,
};

/// The settings' name in the build folder.
const SHAPE: &str = "shape.toml";
/// What an answer takes, below each word that asks for one.
const TAKES: &str = "It takes some minutes, longer than a session waits for a command, so run it in the background. \
                     Its answer holds up nothing.";
/// What an answer without another object proves, below each.
const NO_PROOF: &str = "\"none\" is no proof that a shape is good: the question found the better one in about half of the cases \
                        that it was tried on.";

/// The most bytes of patches that the architect is given. Of the files past it, it gets the names, and reads them itself.
const SHOWN: usize = 200_000;

/// What is kept of an answer that holds a credential.
const WITHHELD: &str = "The answer held a credential, so its words are left out, and so is another main object if it named one.";

/// `shape.toml`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeToml {
    /// From how many points of a row on whoever takes it reads of the question before the code.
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
}

/// What the architect looks at.
#[derive(Clone, Copy, Debug)]
pub enum Looked<'a> {
    /// A shape in words, before the code.
    Words {
        /// The words.
        shape: &'a str,
        /// What the folder holds.
        reads: &'a Reads,
    },
    /// The code of a request, whose files these are.
    Code {
        /// The request.
        pr: &'a PullRequestRef,
        /// Its commit.
        head: &'a Sha,
        /// The files it changes, with their patches.
        files: &'a [FileDiff],
    },
}

/// The repositories whose code a shape in words is read against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reads {
    /// They; empty for a task that has none, whose shape is read against the folder that the question is typed in.
    pub repos: Vec<Repo>,
    /// Whether the row tells that the shape is for them; else they are all that its task has.
    pub told: bool,
}

impl fmt::Display for Reads {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.repos[..] {
            [] => write!(f, "what its asker works on")?,
            [repo] => write!(f, "the whole repository {repo} as it is today")?,
            [first, others @ ..] => {
                write!(
                    f,
                    "these repositories as they are today, each in a folder of its full name: {first}"
                )?;
                for repo in others {
                    write!(f, ", {repo}")?;
                }
            }
        }
        match self.told {
            true => Ok(()),
            false => write!(
                f,
                ". Nothing tells which of them the shape is for: find it by the shape's own words"
            ),
        }
    }
}

impl<'a> Looked<'a> {
    fn pr(self) -> Option<&'a PullRequestRef> {
        match self {
            Looked::Words { .. } => None,
            Looked::Code { pr, .. } => Some(pr),
        }
    }
}

/// Who puts the question about the code of a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asks {
    /// The daemon, once, before it calls the request's architect.
    Daemon,
    /// A member that wants to: the daemon starts no agent on the code of somebody outside the staff.
    Member,
    /// Nobody: no settings say what is asked, it is a design, or none of its rows says in plain words what it gives.
    Nobody,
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
            failed,
            seconds,
            ..
        } = asked;
        let Some(answer) = answer else {
            write!(f, "No answer about {task}/{row} came in {seconds} s")?;
            if let Some(why) = failed {
                write!(f, ": {}", why.trim().trim_end_matches('.'))?;
            }
            return writeln!(f, ". That says nothing about the shape: ask again.");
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

/// What an architect's call says of the question about the design of a request.
pub struct ToldInCall<'a> {
    /// What came of the question.
    pub asked: &'a ShapeAsked,
    /// The request's newest commit.
    pub head: &'a Sha,
}

impl<'a> ToldInCall<'a> {
    /// The newest answer about the code of `pr`, else the newest try that brought none; none where nobody was asked.
    pub fn of(task: &'a Task, pr: &PullRequestRef, head: &'a Sha) -> Option<Self> {
        let told = task
            .shape_in_code(pr)
            .or_else(|| task.tries_in_code(pr).next_back())?;
        Some(ToldInCall {
            asked: &told.asked,
            head,
        })
    }
}

impl fmt::Display for ToldInCall<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ToldInCall { asked, head } = self;
        write!(
            f,
            "- **An architect with an empty memory was asked about its design"
        )?;
        if let Some(at) = &asked.head {
            write!(f, " at `{}`", at.short_sha())?;
            if at != *head {
                write!(f, ", and the request has moved since")?;
            }
        }
        write!(f, ":** ")?;
        if asked.answer.is_none() {
            let why = asked.failed.as_deref().unwrap_or_default();
            let why = why.trim().lines().next().unwrap_or("no reason is known");
            return write!(f, "no answer came: {}.", why.trim_end_matches('.'));
        }
        match asked.proposes() {
            Some(object) => write!(
                f,
                "it proposes another main object, {}. You judge that.",
                object.trim_end_matches('.')
            )?,
            None => write!(f, "it proposes no other main object.")?,
        }
        write!(f, " The questions of your role show the whole answer.")
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The question about the design of the row that `named` gives, as the architect gets it. Refused for anybody but the
    /// row's owner, the architects and the watcher, for a row that nobody wrote in plain words, and a second time at one moment:
    /// an architect alone asks again about the code of a request, at another commit.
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
            && !task.rows_of(pr, Of::Any).iter().any(|one| one == row.id())
        {
            return Err(Refusal::new(format!("{pr} is not for row {}.", row.id())).into());
        }
        let (told, asked) = match looked {
            Looked::Words { .. } => (
                task.shape_in_words(row.id()),
                format!("row {} of {task_id}", row.id()),
            ),
            Looked::Code { pr, head, .. } => {
                let told = task.shape_in_code(pr);
                let moved = |at: &Sha| at != head;
                let again = told
                    .is_some_and(|told| told.asked.head.as_ref().is_some_and(moved))
                    && self.is_architect()?;
                (told.filter(|_| !again), pr.to_string())
            }
        };
        if let Some(told) = told {
            return Err(Refusal::new(format!(
                "{asked} had its question at {}: it is asked once.",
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
                let named = task.rows_of(pr, Of::Any);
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
            Looked::Words { shape, reads } => {
                let _ = write!(
                    text,
                    "\nThe shape, which nobody has built yet:\n\n{}\n\nThe folder holds {reads}. This shape is not in it.\n",
                    shape.trim()
                );
                if !row.files.is_empty() {
                    let _ = writeln!(text, "The shape is for: {}", row.files);
                }
                &settings.words
            }
            Looked::Code { files, .. } => {
                text.push_str(
                    "\nThe folder holds the whole repository with the change under review, which is this:\n",
                );
                let mut left = SHOWN;
                for file in files {
                    let patch = file.patch.as_deref();
                    let patch = patch.filter(|patch| patch.len() <= left);
                    left -= patch.map_or(0, str::len);
                    let _ = write!(text, "\n{} ({})", file.filename, file.status);
                    let _ = match patch {
                        Some(patch) => writeln!(text, ":\n{patch}"),
                        None => writeln!(text, ": its lines are not shown here."),
                    };
                }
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

    /// The repositories whose code a shape of the row that `named` gives is read against: those that its files cell names,
    /// else all that it may work in. Refused for whoever [`Company::pose`] refuses.
    pub fn repos_to_read(
        &self,
        task_id: &TaskId,
        named: &str,
    ) -> Result<Reads, CompanyError> {
        let task = self.store.as_ref().load(task_id.as_str())?;
        let row = self.own_row(&task, task_id, named)?;
        let named = !row.names_none_of(&task.repos);
        let repos = match named {
            true => row.repos_in(&task.repos),
            false => Some(task.works_in(&row))
                .filter(|works| !works.is_empty())
                .unwrap_or_else(|| task.repos.clone()),
        };
        Ok(Reads {
            told: named || repos.len() < 2,
            repos,
        })
    }

    /// The answer about the code of `pr` at `head`, whoever asked; none where nobody did, or no answer came. Refused for
    /// whoever [`Company::pose`] refuses.
    pub fn looked_at(
        &self,
        task_id: &TaskId,
        named: &str,
        (pr, head): (&PullRequestRef, &Sha),
    ) -> Result<Option<ShapeTold>, CompanyError> {
        let task = self.store.as_ref().load(task_id.as_str())?;
        self.own_row(&task, task_id, named)?;
        Ok(task.shape_at(pr, head).cloned())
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
        let watcher = self.session.id == WATCHER;
        match watcher || self.is_architect()? || row.owned_by(name) {
            true => Ok(row),
            false => Err(Refusal::new(format!(
                "only who has row {} of {task_id}, or an architect, asks about its shape.",
                row.id()
            ))
            .into()),
        }
    }

    /// Whether this session is an architect of the staff.
    fn is_architect(&self) -> Result<bool, CompanyError> {
        let staff = self.staff()?;
        let own = staff.by_session(&self.session.id);
        Ok(own.is_some_and(|member| member.role == ARCHITECT))
    }

    /// Who puts the question about the code of `pr`, of `task`.
    pub fn asks_about(
        &self,
        task: &Task,
        pr: &PullRequestRef,
    ) -> Result<Asks, CompanyError> {
        if ShapeToml::of(self.build)?.is_none()
            || task.is_design(pr)
            || self.row_to_ask(task, pr)?.is_none()
        {
            return Ok(Asks::Nobody);
        }
        Ok(match task.outside.contains_key(pr) {
            true => Asks::Member,
            false => Asks::Daemon,
        })
    }

    /// The first row of `pr` that says in plain words what it gives: the question is asked about it.
    pub fn row_to_ask(
        &self,
        task: &Task,
        pr: &PullRequestRef,
    ) -> Result<Option<String>, CompanyError> {
        let named = task.rows_of(pr, Of::Any);
        if named.is_empty() {
            return Ok(None);
        }
        let rows = self.store.as_ref().plan(&task.id)?.rows();
        let told = |id: &&String| {
            rows.iter()
                .any(|row| row.id() == id.as_str() && row.plain.is_some())
        };
        Ok(named.iter().find(told).cloned())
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
        let changes = |repo: &Repo| match looked.pr() {
            Some(pr) => pr.repo == *repo,
            None => take.is_some_and(|take| take.repos.contains(repo)),
        };
        let near = holding.own.iter().chain(&holding.wider).filter(|held| {
            match held.reach.level() {
                Level::Task { rows, .. } => {
                    own.as_ref().is_some_and(|own| rows.contains(own))
                }
                Level::Repository(repo) => changes(repo),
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

    /// What whoever takes `row` of `task` reads of the question before its code, where its points or its route send the
    /// shape to an architect; empty for any other, where nothing is asked, or where it was asked.
    pub fn asks_words(&self, task: &Task, row: &Row) -> Result<String, CompanyError> {
        let Some(settings) = ShapeToml::of(self.build)? else {
            return Ok(String::new());
        };
        let large = row.points.is_some_and(|points| points >= settings.points);
        let mut agree = task.route.iter().flat_map(|route| &route.agree);
        let seen = large || agree.any(|role| role == ARCHITECT);
        if !seen || task.shape_in_words(row.id()).is_some() {
            return Ok(String::new());
        }
        Ok(format!(
            "Before its code its shape goes to an architect: `co shape ask {} {} --body-file <the shape in words> --to <the \
             architect>` asks one question about it and sends both. {TAKES}\n",
            task.id,
            row.id()
        ))
    }

    /// What this member reads after it asked an architect something: that a shape gets the question too, where it has a row
    /// without a request whose shape nobody asked about. Empty where it has none, or where nothing is asked.
    pub fn asks_beside(&self) -> Result<String, CompanyError> {
        if ShapeToml::of(self.build)?.is_none() {
            return Ok(String::new());
        }
        let store = self.store.as_ref();
        let listing = store.tasks()?;
        let staff = self.staff()?;
        let Some(member) = staff.by_session(&self.session.id) else {
            return Ok(String::new());
        };
        let mut open = Vec::new();
        for task in listing.iter() {
            let own = task.row_takes.iter().filter(|(row, take)| {
                let linked = task.requests_of(row, Of::Work).next().is_some();
                take.name == member.name && !linked && task.shape_in_words(row).is_none()
            });
            let own: Vec<(&String, &Take)> = own.collect();
            if own.is_empty() || !task.open() {
                continue;
            }
            let plan = store.plan(&task.id)?;
            let left = own
                .into_iter()
                .filter(|(row, _)| plan.open_row(row).is_some());
            open.extend(left.map(|(row, take)| (take.at, &task.id, row)));
        }
        let newest = open.into_iter().max();
        Ok(newest.map_or_else(String::new, |(_, task, row)| {
            format!(
                "about the shape of a row? `co shape ask {task} {row} --body-file <it>` adds the question to it\n"
            )
        }))
    }

    /// What a reviewer in `role` reads before the code of `pr`, an architect alone: the answers about its rows' shapes in
    /// words, those about their code on another request, named as such, and that about this code, else how to ask. Empty for
    /// anybody else.
    pub(crate) fn asks_code(
        &self,
        (task, pr): (&Task, &PullRequestRef),
        role: &str,
    ) -> Result<String, CompanyError> {
        if role != ARCHITECT || ShapeToml::of(self.build)?.is_none() {
            return Ok(String::new());
        }
        let task_id: TaskId = task.id.parse().map_err(Refusal::of)?;
        let rows = task.rows_of(pr, Of::Any);
        let words = rows.iter().filter_map(|row| task.shape_in_words(row));
        let elsewhere = rows.iter().filter_map(|row| task.shape_elsewhere(row, pr));
        let here = task.shape_in_code(pr);
        let mut text = String::new();
        for told in words.chain(elsewhere).chain(here) {
            if let Some(other) = told
                .asked
                .pr
                .as_ref()
                .map(|other| other.of(task).first())
                .filter(|other| !task.is_one(pr, other.as_ref()))
            {
                let _ = writeln!(
                    text,
                    "The code of another request, {other}, had this answer:"
                );
            }
            let told = Told {
                task: &task_id,
                asked: &told.asked,
                open: told.settled.is_none(),
            };
            let _ = writeln!(text, "{told}");
        }
        let asks = match here {
            Some(_) => Asks::Nobody,
            None => self.asks_about(task, pr)?,
        };
        match (asks, self.row_to_ask(task, pr)?) {
            (Asks::Member, Some(row)) => {
                let _ = writeln!(
                    text,
                    "Ask one question about it first, in a clone at its head: `co shape ask {task_id} {row} --code {pr}`. An \
                     architect with an empty memory answers it, and you judge the answer. {TAKES}\n"
                );
            }
            (Asks::Daemon, _) => match task.tries_in_code(pr).next_back() {
                Some(told) => {
                    let told = Told {
                        task: &task_id,
                        asked: &told.asked,
                        open: false,
                    };
                    let _ = writeln!(text, "{told}");
                }
                None => text.push_str(
                    "An architect with an empty memory is asked one question about it: this command shows the answer once it is \
                     there, some minutes after the request is ready.\n",
                ),
            },
            _ => {}
        }
        Ok(text)
    }
}

impl Company<'_> {
    /// `asked` without the words of its answer where they hold a credential, which may go over several lines. An answer is
    /// paid for and asked for once, so it still counts as one.
    pub fn without_credentials(&self, asked: ShapeAsked) -> ShapeAsked {
        let answer = asked.answer.map(|answer| match self.clean(&answer) {
            Ok(()) => answer,
            Err(_) => WITHHELD.to_owned(),
        });
        let failed = asked.failed.filter(|why| self.clean(why).is_ok());
        ShapeAsked {
            answer,
            failed,
            ..asked
        }
    }

    /// Notes what came of the question about a row of `task_id`.
    pub fn note_shape(
        &mut self,
        task_id: &TaskId,
        asked: ShapeAsked,
    ) -> Result<(), CompanyError> {
        for words in asked.answer.iter().chain(&asked.failed) {
            self.clean(words)?;
        }
        let store = self.store;
        store.write(|write| {
            self.append(write, task_id.as_str(), asked.clone().into(), None)?;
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
