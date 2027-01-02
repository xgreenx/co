//! `page.mail`: in which open tasks something was said to the owner that they have not read.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::Arc,
};

use co_core::{
    Refusal,
    TaskId,
    daemon::{
        Route,
        Serves,
    },
};
use co_ledger::{
    Projects,
    decisions::RowName,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    decisions::Places,
    reader::Reader,
    seen::Seen,
    talk::{
        Judge,
        TaskTalk,
        pieces::{
            Logged,
            Piece,
        },
    },
};

/// `page.mail`: the open tasks with something unread.
pub struct MailRoute;

impl Route for MailRoute {
    const NAME: &'static str = "page.mail";
    type Ask = ();
    type Answer = Mail;
    const WRITES: bool = false;
}

/// The open tasks where something is unread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mail {
    /// They, by id.
    pub tasks: Vec<TaskMail>,
}

/// What the owner has not read in a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskMail {
    /// The task.
    pub task: TaskId,
    /// How many entries of its talk stand above the last one that the owner was shown. It is no sum of `rows`: a merge for
    /// two rows counts at both, and an entry of no row at none.
    pub unread: usize,
    /// The rows of its plan with something unread, by name, those that ended too.
    pub rows: Vec<RowMail>,
}

/// What the owner has not read at a row of a task's plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowMail {
    /// The row.
    pub row: RowName,
    /// How many entries of its own talk they were not shown, there or in that of the whole task.
    pub unread: usize,
}

/// The `page.mail` route's handler.
pub struct Unread<S> {
    /// The talk of each task.
    pub talk: Arc<TaskTalk<S>>,
    /// How far the owner read each.
    pub seen: Arc<Seen>,
}

impl<S: Send + Sync> Serves for Unread<S> {
    type Route = MailRoute;
    type Error = Refusal;

    /// What the page may show of each open task, as its talk shows it: a hidden entry counts nowhere.
    fn serve(&self, (): ()) -> Result<Mail, Refusal> {
        let TaskTalk { staff, screens, .. } = &*self.talk;
        let reader = Reader::of(staff, &**screens)?;
        let projects = Projects::of(&self.talk.build)?;
        let (open, places) = staff.read(|index, _| {
            let open = index
                .open()
                .filter_map(|task| Some((task.id.parse().ok()?, Logged::of(task))));
            (
                open.collect::<BTreeMap<TaskId, _>>(),
                Places::of(index, projects),
            )
        })?;
        let words = self.talk.words.all()?;
        let upto = self.seen.upto()?;
        let mut tasks = Vec::new();
        for (task, logged) in open {
            let repos = places.of_task(task.as_str()).unwrap_or_default();
            if reader
                .may_show(MailRoute::NAME, &task, Some(&logged.title), repos)
                .is_err()
            {
                continue;
            }
            let judge = Judge {
                reader: &reader,
                staff: &[],
                places: &places,
                repos,
                task: Some(&task),
            };
            let Logged {
                mut merges,
                entries,
                ..
            } = logged;
            // A day is unread where one of its merges is, and most were read long ago.
            merges.retain(|merge| {
                upto.passes(&task, &merge.rows, &merge.place())
                    && reader.names_pr(&merge.pr, repos)
            });
            let of_task = self.talk.of_task(Some(&task), &words);
            let mut all: BTreeMap<_, _> = of_task.into_iter().map(Piece::said).collect();
            self.talk.add_answers(&mut all)?;
            self.talk.add_logged(&mut all, &task, entries);
            all.retain(|place, piece| {
                upto.passes(&task, piece.row(), place) && judge.mail(piece).is_some()
            });
            let days = |row: Option<&RowName>| {
                let of_row = merges
                    .iter()
                    .filter(|merge| row.is_none_or(|row| merge.rows.contains(row)));
                let days = of_row.map(|merge| merge.place().day());
                days.collect::<BTreeSet<_>>().len()
            };
            let unread = all.len() + days(None);
            if unread == 0 {
                continue;
            }
            let mut rows: BTreeMap<&RowName, usize> = BTreeMap::new();
            for row in all.values().filter_map(Piece::row) {
                *rows.entry(row).or_default() += 1;
            }
            let merged: BTreeSet<&RowName> =
                merges.iter().flat_map(|merge| &merge.rows).collect();
            for row in merged {
                *rows.entry(row).or_default() += days(Some(row));
            }
            let rows = rows.into_iter().filter(|(_, unread)| *unread > 0);
            let rows = rows.filter_map(|(row, unread)| {
                let row = judge.row(Some(row))?;
                Some(RowMail { row, unread })
            });
            let rows = rows.collect();
            tasks.push(TaskMail { task, unread, rows });
        }
        Ok(Mail { tasks })
    }
}
