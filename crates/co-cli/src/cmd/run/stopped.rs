//! The runs that the owner's stop with excepted rows holds. A run is for the row it names; else for the unfinished rows its
//! member owns in the task it names, or for that task as a whole where the member owns none there, as a reviewer's
//! run is; else for every unfinished row its member owns. It goes on where one of those rows goes on, or is the member's
//! review of a request from outside the company.

use co_core::{
    At,
    Refusal,
    TaskId,
    company::OWNER,
};
use co_run::{
    Out,
    What,
};
use co_store::{
    roster::Hold,
    store::ReadStore,
    task::Tasks as _,
};

/// The owner's stop as it stands for the runs of one member.
pub(crate) struct Stopped {
    hold: Hold,
    /// The unfinished rows the member owns.
    owned: Vec<Owned>,
}

/// An open row that the member owns.
struct Owned {
    task: String,
    row: String,
    /// Whether the stop holds its runs: those of a review of a request from outside the company go on, though no push does.
    held: bool,
}

impl Stopped {
    /// The stop as it stands for the runs of `owner`. None while no hold stands, and while one stops every turn: the
    /// queue waits that one out.
    pub(crate) fn of(store: &ReadStore, owner: &str) -> Result<Option<Stopped>, Refusal> {
        match store.roster()?.hold.clone() {
            Some(hold) if !hold.of_every_turn() => {
                Stopped::with(store, owner, hold).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// Why the stop holds `what`, reading the tasks and plans only when `what` is not already excepted by name.
    pub(crate) fn why_for(
        store: &ReadStore,
        owner: &str,
        what: &What,
    ) -> Result<Option<String>, Refusal> {
        let Some(hold) = store
            .roster()?
            .hold
            .clone()
            .filter(|hold| !hold.of_every_turn())
        else {
            return Ok(None);
        };
        if let (Some(task), Some(row)) = (&what.task, &what.row)
            && !hold.holds(task.as_str(), row)
        {
            return Ok(None);
        }
        Ok(Stopped::with(store, owner, hold)?.why(
            what.task.as_ref(),
            what.row.as_deref(),
            &what.command,
        ))
    }

    /// The stop as it stands for the work of `owner`, a stop of every turn too; none while no hold stands.
    pub(crate) fn standing(
        store: &ReadStore,
        owner: &str,
    ) -> Result<Option<Stopped>, Refusal> {
        store
            .roster()?
            .hold
            .clone()
            .map(|hold| Stopped::with(store, owner, hold))
            .transpose()
    }

    /// The task and the id of the open row that `owner` owns; none where it owns no row or several.
    pub(crate) fn one_row(
        store: &ReadStore,
        owner: &str,
    ) -> Result<Option<(TaskId, String)>, Refusal> {
        let mut own = Vec::new();
        for task in store.tasks()?.tasks.into_iter().filter(|task| task.open()) {
            let rows = store.plan(&task.id)?.open_rows().into_iter();
            let rows = rows.filter(|row| row.owned_by(owner));
            own.extend(rows.map(|row| (task.id.clone(), row.id().to_owned())));
        }
        match own.as_slice() {
            [(task, row)] => Ok(task.parse().ok().map(|task| (task, row.clone()))),
            _ => Ok(None),
        }
    }

    /// `hold` for `owner`, with the unfinished rows it owns.
    fn with(store: &ReadStore, owner: &str, hold: Hold) -> Result<Stopped, Refusal> {
        let mut owned = Vec::new();
        for task in store.tasks()?.tasks.into_iter().filter(|task| task.open()) {
            let rows = store.plan(&task.id)?.open_rows().into_iter();
            owned.extend(rows.filter(|row| row.owned_by(owner)).map(|row| Owned {
                task: task.id.clone(),
                row: row.id().to_owned(),
                held: hold.stops(&task, &row),
            }));
        }
        Ok(Stopped { hold, owned })
    }

    /// Why the stop holds a run of `task` for `row`, with the command that adds it for a row that goes on; none where
    /// the run goes on.
    pub(crate) fn why(
        &self,
        task: Option<&TaskId>,
        row: Option<&str>,
        command: &[String],
    ) -> Option<String> {
        let held = match (task, row) {
            (Some(task), Some(row)) => {
                match self.of_task(task.as_str()).find(|owned| owned.row == row) {
                    Some(owned) => owned.held,
                    None => self.hold.holds(task.as_str(), row),
                }
            }
            (Some(task), None) if self.of_task(task.as_str()).next().is_none() => {
                self.hold.holds_all(task.as_str())
            }
            (Some(task), None) => self.of_task(task.as_str()).all(|owned| owned.held),
            (None, _) => self.owned.iter().all(|owned| owned.held),
        };
        if !held {
            return None;
        }
        // The member's own row that goes on, else one of the task's, else any.
        let mine = self
            .owned
            .iter()
            .find(|owned| !owned.held)
            .map(|owned| (owned.task.as_str(), Some(owned.row.as_str())));
        let of_task = task.and_then(|task| {
            Some((task.as_str(), Some(self.hold.going(task.as_str()).next()?)))
        });
        let any =
            self.hold
                .except
                .names()
                .next()
                .map(|named| match named.split_once('/') {
                    Some((task, row)) => (task, Some(row)),
                    None => (named, None),
                });
        let again = match mine.or(of_task).or(any) {
            Some((task, row)) => {
                let words = shlex::try_join(command.iter().map(String::as_str))
                    .unwrap_or_default();
                let row = row.map(|row| format!(" --row {row}")).unwrap_or_default();
                format!(
                    "; a run for work that goes on names it: `co run add --task {task}{row} -- {words}`"
                )
            }
            None => String::new(),
        };
        Some(format!("{}{again}", self.hold))
    }

    /// The unfinished rows of `task` that the member owns.
    fn of_task<'s>(&'s self, task: &'s str) -> impl Iterator<Item = &'s Owned> {
        self.owned.iter().filter(move |owned| owned.task == task)
    }

    /// Whether the member owns unfinished rows and it holds each of them. One without such a row goes on: its turns are for
    /// others' work, which the stop lets go on in part.
    pub(crate) fn holds_each_row(&self) -> bool {
        !self.owned.is_empty() && self.owned.iter().all(|owned| owned.held)
    }

    /// The stop itself.
    pub(crate) fn hold(&self) -> &Hold {
        &self.hold
    }

    /// Whether it holds `row` of `task`.
    pub(crate) fn holds_row(&self, task: &str, row: &str) -> bool {
        self.hold.holds(task, row)
    }

    /// Whether it holds a pull request of `task` linked for `rows` ([`Hold::holds_request`]).
    pub(crate) fn holds_request(&self, task: &str, rows: &[String]) -> bool {
        self.hold.holds_request(task, rows)
    }

    /// The rows of `task` whose pushes go on: the member's own first, then the task's others.
    pub(crate) fn going<'s>(&'s self, task: &'s str) -> impl Iterator<Item = &'s str> {
        let own = self.of_task(task).map(|owned| owned.row.as_str());
        let own = own.filter(move |row| !self.hold.holds(task, row));
        own.chain(self.hold.going(task))
    }

    /// The member's open row, where it owns one alone, as its task and its id.
    pub(crate) fn only_row(&self) -> Option<(&str, &str)> {
        match self.owned.as_slice() {
            [owned] => Some((&owned.task, &owned.row)),
            _ => None,
        }
    }

    /// Who takes a waiting run out at its turn, and why; none where it goes on.
    pub(crate) fn out(&self, what: &What, at: At) -> Option<Out> {
        let why = self.why(what.task.as_ref(), what.row.as_deref(), &what.command)?;
        Some(Out {
            by: format!("{OWNER}'s stop"),
            why,
            at,
        })
    }
}
