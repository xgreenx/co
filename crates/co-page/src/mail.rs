//! `page.mail`: in which open tasks something was said to the owner that they have not read.

use std::collections::BTreeMap;
use std::sync::Arc;

use co_core::daemon::{Route, Serves};
use co_core::{Refusal, TaskId};
use co_ledger::Projects;
use co_ledger::decisions::RowName;
use co_shown::Line;
use serde::{Deserialize, Serialize};

use crate::decisions::Places;
use crate::plans::Plans;
use crate::reader::Reader;
use crate::seen::Seen;
use crate::talk::pieces::{Logged, Piece};
use crate::talk::{Judge, TaskTalk};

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
    /// How many entries of its talk stand above the last one that the owner was shown, less those read in the talk of
    /// their row.
    pub unread: usize,
    /// The rows of its plan in whose own talk something is unread, by name, less those the page never shows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<RowMail>,
}

/// What the owner has not read in the talk of a row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowMail {
    /// The row.
    pub row: Line,
    /// How many entries of its talk stand above the last one that the owner was shown, there or in its task's.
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
            (open.collect::<BTreeMap<TaskId, _>>(), Places::of(index, projects))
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
                plan: None,
            };
            let of_task = self.talk.of_task(Some(&task), &words);
            let mut all: BTreeMap<_, _> = of_task.into_iter().map(Piece::said).collect();
            self.talk.add_answers(&mut all)?;
            all.extend(self.talk.questions(&task));
            all.extend(logged.notes);
            all.extend(Piece::by_day(reader.shown_merges(logged.merges, repos)));
            let mut left = Vec::new();
            for (place, piece) in all.iter().filter(|(place, _)| *place > upto.of(&task)) {
                // What was read in the talk of its row is read here too: a day of merges once each row's part is.
                let mut parts = piece.parts(place, &logged.rows);
                parts.retain(|row, place| row.as_ref().is_none_or(|row| *place > upto.of_row(&task, row)));
                if !parts.is_empty() && judge.mail(piece).is_some() {
                    left.push((piece, parts));
                }
            }
            // Few tasks have something unread of a row, and only those read their plan.
            let rowed = left.iter().any(|(_, parts)| parts.keys().any(Option::is_some));
            let plans = Plans::of(&self.talk.store, rowed.then(|| task.clone()).into_iter());
            let (mut unread, mut rows) = (0, BTreeMap::<RowName, RowMail>::new());
            for (piece, parts) in left {
                // A request stands in the talk without its row; what is about a row the page never shows does not.
                let mut stands = matches!(piece, Piece::Merged(_));
                for row in parts.into_keys() {
                    let Some(name) = row else {
                        stands = true;
                        continue;
                    };
                    if let Some(row) = reader.row_line(&name, &task, plans.get(&task), repos) {
                        rows.entry(name).or_insert(RowMail { row, unread: 0 }).unread += 1;
                        stands = true;
                    }
                }
                unread += usize::from(stands);
            }
            if unread > 0 {
                let rows = rows.into_values().collect();
                tasks.push(TaskMail { task, unread, rows });
            }
        }
        Ok(Mail { tasks })
    }
}
