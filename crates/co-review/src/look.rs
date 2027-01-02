//! How to see that what a pull request brings works once it is live, in the words of whoever builds it, which its
//! reviewers read with the change.

use std::{
    collections::BTreeSet,
    fmt,
    str::FromStr,
};

use co_core::{
    PrLook,
    PullRequestRef,
    Refusal,
    Refuses,
    TaskId,
};
use co_store::{
    Joint,
    order::Subtask,
    store::ReadStore,
    task::{
        Of,
        Task,
        Tasks as _,
    },
};
use thiserror::Error;

use crate::company::{
    Company,
    CompanyError,
};

/// The most characters of such a line.
const LONGEST: usize = 300;

/// One line that a member says of a request, such as the command that shows it live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OneLine(pub(crate) String);

/// A text that is no such line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("one line of at most {LONGEST} characters says it")]
pub struct OneLineError;

impl Refuses for OneLineError {}

impl AsRef<str> for OneLine {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl FromStr for OneLine {
    type Err = OneLineError;

    fn from_str(text: &str) -> Result<OneLine, OneLineError> {
        let line = text.trim();
        let fits = line.chars().count() <= LONGEST && !line.contains(char::is_control);
        match fits && !line.is_empty() {
            true => Ok(OneLine(line.to_owned())),
            false => Err(OneLineError),
        }
    }
}

/// How to see it live, and what that has to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LookWords {
    /// The command to run, or where to look.
    pub how: OneLine,
    /// What it has to show.
    pub shows: OneLine,
}

/// The open rows that a pull request is for and that nobody told how to see live, each with the member that took it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Untold {
    task: String,
    pr: PullRequestRef,
    rows: Vec<(String, Option<String>)>,
}

impl Untold {
    /// What of it other members than the one named `own` have to say; none where that is nothing.
    fn of_others(mut self, own: Option<&String>) -> Option<Untold> {
        self.rows
            .retain(|(_, by)| by.is_some() && by.as_ref() != own);
        (!self.rows.is_empty()).then_some(self)
    }
}

impl fmt::Display for Untold {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Untold { task, pr, rows } = self;
        writeln!(
            f,
            "How will somebody see it work once it is live? One command or one look, and what it has to show; the reviewers \
             read it too:"
        )?;
        rows.iter().try_for_each(|(row, by)| {
            let by = by.as_ref().map_or(String::new(), |by| format!(", {by}'s"));
            writeln!(
                f,
                "- {row}{by}: `co pr link {task} {pr} --row {row} --look \"<command, or where to look>\" --shows \"<what it \
                 has to show>\"`"
            )
        })
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The open rows of `task` that `pr` is for, that change a program, and that nobody told how to see live; none where
    /// each is told.
    pub(crate) fn untold_looks(
        &self,
        task: &Task,
        pr: &PullRequestRef,
    ) -> Result<Option<Untold>, CompanyError> {
        let plan = self.store.as_ref().plan(&task.id)?;
        let of_pr = task.rows_of(pr, Of::Work);
        let rows: Vec<_> = plan
            .open_rows()
            .iter()
            .filter(|row| of_pr.iter().any(|id| id == row.id()))
            .filter(|row| row.builds() != Some(false) && task.look_of(row.id()).is_none())
            .map(|row| (row.id().to_owned(), row.taker().map(str::to_owned)))
            .collect();
        Ok((!rows.is_empty()).then(|| Untold {
            task: task.id.clone(),
            pr: pr.clone(),
            rows,
        }))
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The rows of `pr` as its author has them beside those of others; none where no other member took an open one, or its
    /// author has none.
    pub fn joint(&self, pr: &PullRequestRef) -> Result<Option<Joint>, CompanyError> {
        let listing = self.store.as_ref().tasks()?;
        let Some(task) = listing.task_of(&pr.into()) else {
            return Ok(None);
        };
        let author = task.prs.get(pr).and_then(|author| task.names.get(author));
        let plan = self.store.as_ref().plan(&task.id)?;
        let of_pr = task.rows_of(pr, Of::Work);
        let rows = plan.open_rows();
        let taken = rows
            .iter()
            .filter(|row| of_pr.iter().any(|id| id == row.id()))
            .filter_map(|row| Some((row.id(), row.taker()?)));
        let (own, others): (Vec<_>, Vec<_>) =
            taken.partition(|(_, by)| author.is_some_and(|author| author == by));
        let (Some((row, _)), false) = (own.first(), others.is_empty()) else {
            return Ok(None);
        };
        let untold = self.untold_looks(task, pr)?;
        let lacks = untold.and_then(|untold| untold.of_others(author));
        Ok(Some(Joint {
            own: Subtask {
                task: task.id.parse().map_err(Refusal::of)?,
                row: (*row).to_owned(),
            },
            filled: lacks.is_none() && self.asks_authors(Some(&pr.repo))?,
        }))
    }
}

impl Company<'_> {
    /// Whether the task links or joined `pr`, whoever did it.
    pub fn links(
        &self,
        task_id: &TaskId,
        pr: &PullRequestRef,
    ) -> Result<bool, CompanyError> {
        let task = self.store.load(task_id.as_str())?;
        Ok(task.prs.contains_key(pr) || task.joined_prs().any(|joined| joined == pr))
    }

    /// The row that `words` tell how to see live: the one `named`, or the only one of `pr`, which a link brings `more` rows.
    /// Refused where that is no one open row, or the words may not be public.
    pub fn row_to_see(
        &self,
        task_id: &TaskId,
        pr: &PullRequestRef,
        (named, more): (&[String], &[String]),
        words: &LookWords,
    ) -> Result<String, CompanyError> {
        let LookWords { how, shows } = words;
        self.clean(&how.0)?;
        self.clean(&shows.0)?;
        let task = self.store.load(task_id.as_str())?;
        let rows: BTreeSet<&String> =
            task.rows_of(pr, Of::Any).iter().chain(more).collect();
        let row = match (named, rows.first()) {
            ([row], _) => row,
            ([], Some(only)) if rows.len() == 1 => *only,
            _ => {
                let rows: Vec<&str> = rows.into_iter().map(String::as_str).collect();
                let of = match rows.is_empty() {
                    true => String::new(),
                    false => format!(", of those of {pr}: {}", rows.join(", ")),
                };
                return Err(Refusal::new(format!(
                    "a look is for one row: name it with one --row{of}."
                ))
                .into());
            }
        };
        if !rows.contains(row) {
            return Err(Refusal::new(format!("{pr} is not for row {row}.")).into());
        }
        self.open_row(task_id, row)?;
        Ok(row.clone())
    }

    /// Records `words` as how to see one of the rows of `pr` live: the one `named`, or its only one. Whoever builds the row
    /// says it, whoever linked the request. What is recorded already is written no second time.
    pub fn say_look(
        &mut self,
        task_id: &TaskId,
        pr: &PullRequestRef,
        named: &[String],
        words: &LookWords,
    ) -> Result<(), CompanyError> {
        let row = self.row_to_see(task_id, pr, (named, &[]), words)?;
        let LookWords { how, shows } = words;
        let look = PrLook {
            url: pr.clone().into(),
            row,
            how: how.0.clone(),
            shows: shows.0.clone(),
        };
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let same = |told: &PrLook| {
                (&told.how, &told.shows) == (&look.how, &look.shows)
                    && told.url.of(&task).first() == look.url.of(&task).first()
            };
            if !task.looks.get(&look.row).is_some_and(same) {
                self.append(write, task_id.as_str(), look.clone().into(), None)?;
            }
            Ok(())
        })
    }

    /// What is still to be said of how to see the rows of `pr` live; empty where nothing is, or where no questions are asked.
    pub fn asks_looks(
        &self,
        task_id: &TaskId,
        pr: &PullRequestRef,
    ) -> Result<String, CompanyError> {
        if !self.asks_authors(Some(&pr.repo))? {
            return Ok(String::new());
        }
        let task = self.store.load(task_id.as_str())?;
        let untold = self.untold_looks(&task, pr)?;
        Ok(untold.map_or(String::new(), |untold| untold.to_string()))
    }

    /// Refused where another member took a row of `pr` and nobody told how to see it live, naming who has to: the author's
    /// form asks for no such row.
    pub fn others_told(
        &self,
        task_id: &TaskId,
        pr: &PullRequestRef,
    ) -> Result<(), CompanyError> {
        if !self.asks_authors(Some(&pr.repo))? {
            return Ok(());
        }
        let task = self.store.load(task_id.as_str())?;
        let own = task.names.get(task.member_id(&self.session.id));
        let untold = self.untold_looks(&task, pr)?;
        match untold.and_then(|untold| untold.of_others(own)) {
            None => Ok(()),
            Some(untold) => Err(Refusal::new(untold.to_string().trim_end()).into()),
        }
    }
}
