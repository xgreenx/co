//! The open rows that ask for much the same as a new one.

use std::{
    collections::BTreeSet,
    fmt,
    sync::Arc,
};

use co_core::{
    PlanSplit,
    TaskId,
};
use co_ledger::Likeness;
use co_store::{
    Label,
    Plan,
    Row,
    store::ReadStore,
    task::{
        Task,
        Tasks as _,
    },
};

use super::{
    NAMED,
    Owned,
    Splits as _,
    Unanswered,
};
use crate::{
    company::{
        Company,
        CompanyError,
    },
    plan::Rewrite,
};

/// So many near rows are shown of a new one.
const SHOWN: usize = 3;

/// The new rows of a plan that open ones are near to, each with those.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct NearRows(Vec<(String, Vec<NearRow>)>);

/// An open row that a new one is near to.
#[derive(Clone, Debug, PartialEq, Eq)]
struct NearRow {
    /// Its task and id, `T-0001/Menu`.
    row: String,
    /// What it is called.
    says: String,
    /// The files that both own.
    files: BTreeSet<String>,
}

impl NearRows {
    /// Whether no new row has one.
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// An open row and its task.
struct Standing {
    task: Arc<Task>,
    row: Row,
}

impl Standing {
    /// This row, as one that is near to `new`.
    fn near(&self, new: &Standing) -> NearRow {
        let (mine, its) = (
            Owned::of(&self.row, &self.task),
            Owned::of(&new.row, &new.task),
        );
        let pairs = mine
            .iter()
            .flat_map(|file| its.iter().map(move |other| (file, other)));
        let files = pairs.filter_map(|(file, other)| file.shared_with(other));
        NearRow {
            row: format!("{}/{}", self.task.id, self.row.id()),
            says: Label::from(self.row.label.as_str()).name,
            files: files.map(|(_, path)| path.to_owned()).collect(),
        }
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The open rows near to those of `rows` that are new in the plan `text` of `task`, which replaces `held`, or that the
    /// owner's words opened and no planner answered for. A pair of new rows stands once. The rows of another task whose
    /// texts stay with its members are passed over.
    pub(crate) fn near_rows(
        &self,
        task: &TaskId,
        rows: &[String],
        (held, text): (&str, &str),
    ) -> Result<NearRows, CompanyError> {
        let store = self.store.as_ref();
        let closed = self.build.closed_tasks()?;
        let held = Plan::from(held);
        let mut open: Vec<Standing> = Vec::new();
        let mut new: BTreeSet<usize> = BTreeSet::new();
        for one in store.tasks()?.tasks {
            let own = one.id == task.as_str();
            if !one.open() || !own && closed.named(&one.id).is_some() {
                continue;
            }
            let plan = match own {
                true => Arc::new(Plan::from(text)),
                false => store.plan(&one.id)?,
            };
            let owed = one.last_split().filter(|last| last.answer.is_none());
            let owed = owed.map_or(&[][..], |last| &last.rows);
            for row in plan.open_rows() {
                let id = row.id();
                let stood = held.every().iter().any(|row| row.id() == id);
                if own
                    && rows.iter().any(|row| row == id)
                    && (!stood || owed.iter().any(|row| row == id))
                {
                    new.insert(open.len());
                }
                let task = Arc::clone(&one);
                open.push(Standing { task, row });
            }
        }
        if new.is_empty() {
            return Ok(NearRows::default());
        }
        let texts: Vec<Vec<String>> =
            open.iter().map(|one| one.row.sentences()).collect();
        let likeness = Likeness::of(&texts);
        // A long text may be near to a short one that is not near to it, so each new row is asked for its own.
        let mut named: BTreeSet<(usize, usize)> = BTreeSet::new();
        let mut rows = Vec::new();
        for &at in &new {
            let mut near = likeness.near(at);
            near.retain(|other| !named.contains(&(*other, at)));
            near.truncate(SHOWN);
            if near.is_empty() {
                continue;
            }
            named.extend(near.iter().map(|other| (at, *other)));
            let near = near.into_iter().map(|other| open[other].near(&open[at]));
            rows.push((open[at].row.id().to_owned(), near.collect()));
        }
        Ok(NearRows(rows))
    }

    /// What `rewrite` lacks where `split`, its line that makes `text` of the plan `held`, has an answer that says nothing of
    /// the open rows near to a new one; none where it says it, or there is none.
    pub(crate) fn answers_near(
        &self,
        rewrite: &Rewrite<'_>,
        split: &PlanSplit,
        (held, text): (&str, &str),
    ) -> Result<Option<Unanswered>, CompanyError> {
        let silent = split.answer.as_ref().is_some_and(|why| why.near.is_none());
        if !silent
            || self
                .near_rows(rewrite.task_id, &split.rows, (held, text))?
                .is_empty()
        {
            return Ok(None);
        }
        let why =
            "a new row is near an open one, and the answer says nothing under `near`";
        let lacks = rewrite.unanswered(split.rows.clone(), (held, text), why.to_owned());
        Ok(Some(lacks))
    }
}

impl fmt::Display for NearRows {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (new, near) in &self.0 {
            writeln!(f, "- `{new}` asks for much the same as:")?;
            for NearRow { row, says, files } in near {
                write!(f, "  - {row}: {says}")?;
                if !files.is_empty() {
                    let named: Vec<&str> =
                        files.iter().take(NAMED).map(String::as_str).collect();
                    write!(f, " (both own `{}`)", named.join("`, `"))?;
                }
                f.write_str("\n")?;
            }
        }
        match self.is_empty() {
            true => Ok(()),
            false => f.write_str(
                "Extend the open row in place of a new one, or say what differs. A part that both need is one row's, and the \
                 other names that row in `after`.\n",
            ),
        }
    }
}
