//! `page.mail`: in which open tasks something was said to the owner that they have not read.

use std::{
    collections::BTreeMap,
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
use co_ledger::Projects;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    decisions::Places,
    place::Place,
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
    /// How many entries of its talk stand above the last one that the owner was shown.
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
        for (
            task,
            Logged {
                title,
                merges,
                notes,
            },
        ) in open
        {
            let repos = places.of_task(task.as_str()).unwrap_or_default();
            if reader
                .may_show(MailRoute::NAME, &task, Some(&title), repos)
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
            let of_task = self.talk.of_task(Some(&task), &words);
            let mut all: BTreeMap<_, _> = of_task.into_iter().map(Piece::said).collect();
            self.talk.add_answers(&mut all)?;
            all.extend(self.talk.questions(&task));
            all.extend(notes);
            all.extend(Piece::by_day(reader.shown_merges(merges, repos)));
            let counts = |(place, piece): &(&Place, &Piece<'_>)| {
                upto.leaves(&task, place, piece) && judge.mail(piece).is_some()
            };
            let unread = all.iter().filter(counts).count();
            if unread > 0 {
                tasks.push(TaskMail { task, unread });
            }
        }
        Ok(Mail { tasks })
    }
}
