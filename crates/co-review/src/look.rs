//! How to see that what a pull request brings works once it is live, in the words of its author, which its reviewers read
//! with the change.

use std::{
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
    store::ReadStore,
    task::{
        Task,
        Tasks as _,
    },
};
use thiserror::Error;

use crate::company::{
    Company,
    CompanyError,
};

/// The most characters of one of the two texts.
const LONGEST: usize = 300;

/// One line of a look's words: the command to run or where to look, or what that has to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LookLine(String);

/// A text that is no such line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("one line of at most {LONGEST} characters says it")]
pub struct LookLineError;

impl Refuses for LookLineError {}

impl FromStr for LookLine {
    type Err = LookLineError;

    fn from_str(text: &str) -> Result<LookLine, LookLineError> {
        let line = text.trim();
        let fits = line.chars().count() <= LONGEST && !line.contains(char::is_control);
        match fits && !line.is_empty() {
            true => Ok(LookLine(line.to_owned())),
            false => Err(LookLineError),
        }
    }
}

/// How to see it live, and what that has to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LookWords {
    /// The command to run, or where to look.
    pub how: LookLine,
    /// What it has to show.
    pub shows: LookLine,
}

/// The rows that a pull request is for and whose last look nobody told yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Untold<'a> {
    task: &'a str,
    pr: &'a PullRequestRef,
    rows: Vec<String>,
}

impl fmt::Display for Untold<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Untold { task, pr, rows } = self;
        writeln!(
            f,
            "How will somebody see {} work once it is live? One command or one look, and what it has to show; its \
             reviewers read it too: `co pr link {task} {pr} --look \"<command, or where to look>\" --shows \"<what it has \
             to show>\"`.",
            rows.join(", ")
        )
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The rows of `task` that `pr` is for, that change a program, and that no pull request of theirs tells how to see live;
    /// none where each is told.
    pub(crate) fn lacks_words<'a>(
        &self,
        task: &'a Task,
        pr: &'a PullRequestRef,
    ) -> Result<Option<Untold<'a>>, CompanyError> {
        let plan = self.store.as_ref().plan(&task.id)?;
        let builds = |id: &String| {
            plan.one_row(id)
                .is_ok_and(|row| row.builds() != Some(false))
        };
        let rows: Vec<String> = task
            .rows_of(pr)
            .iter()
            .filter(|id| task.look_of(id).is_none() && builds(id))
            .cloned()
            .collect();
        Ok((!rows.is_empty()).then_some(Untold {
            task: &task.id,
            pr,
            rows,
        }))
    }
}

impl Company<'_> {
    /// Records `words` as how to see `pr` live, for the member who linked it; what is recorded already is written no second
    /// time. Says which of its rows still lack such words, empty where none does or where no questions are asked.
    pub fn say_look(
        &mut self,
        task_id: &TaskId,
        pr: &PullRequestRef,
        words: Option<LookWords>,
    ) -> Result<String, CompanyError> {
        if let Some(LookWords { how, shows }) = words {
            self.clean(&how.0)?;
            self.clean(&shows.0)?;
            let look = PrLook {
                url: pr.clone(),
                how: how.0,
                shows: shows.0,
            };
            let store = self.store;
            store.write(|write| {
                let task = write.load(task_id.as_str())?;
                let member = task.member_id(&self.session.id);
                if task.prs.get(pr).is_none_or(|by| by != member) {
                    let why = format!("only the author of {pr} says how to see it live.");
                    return Err(CompanyError::from(Refusal::new(why)));
                }
                if task.looks.get(pr) != Some(&look) {
                    self.append(write, task_id.as_str(), look.into(), None)?;
                }
                Ok(())
            })?;
        }
        if !self.asks_authors()? {
            return Ok(String::new());
        }
        let task = self.store.load(task_id.as_str())?;
        let untold = self.lacks_words(&task, pr)?;
        Ok(untold.map_or(String::new(), |untold| untold.to_string()))
    }
}
