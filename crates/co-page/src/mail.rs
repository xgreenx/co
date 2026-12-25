//! `page.mail`: in which open tasks something was said to the owner that they have not read, or a question waits on them.

use std::collections::BTreeMap;
use std::sync::Arc;

use co_core::daemon::{Route, Serves};
use co_core::{At, PullRequestRef, Refusal, TaskId};
use co_ledger::Projects;
use serde::{Deserialize, Serialize};

use crate::decisions::Places;
use crate::reader::{Links as _, Reader};
use crate::seen::Seen;
use crate::talk::pieces::Piece;
use crate::talk::{Judge, TaskTalk};

/// `page.mail`: the open tasks with a sign for the owner.
pub struct MailRoute;

impl Route for MailRoute {
    const NAME: &'static str = "page.mail";
    type Ask = ();
    type Answer = Mail;
    const WRITES: bool = false;
}

/// The open tasks where something is unread or waits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mail {
    /// They, by id.
    pub tasks: Vec<TaskMail>,
}

/// What a task has for the owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskMail {
    /// The task.
    pub task: TaskId,
    /// How many entries of its talk stand above the last one that the owner was shown.
    pub unread: usize,
    /// Whether a question of the task waits on the owner.
    pub asks: bool,
}

/// The `page.mail` route's handler.
pub struct Unread<S> {
    /// The talk of each task.
    pub talk: Arc<TaskTalk<S>>,
    /// How far the owner read each.
    pub seen: Arc<Seen>,
}

/// What the staff's index knows of an open task.
struct OpenTask {
    title: String,
    merges: Vec<(PullRequestRef, At)>,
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
            let open = index.open().filter_map(|task| {
                let known = OpenTask {
                    title: task.title.clone(),
                    merges: task.merges(),
                };
                Some((task.id.parse().ok()?, known))
            });
            (open.collect::<BTreeMap<TaskId, _>>(), Places::of(index, projects))
        })?;
        let words = self.talk.words.all()?;
        let upto = self.seen.upto()?;
        let mut tasks = Vec::new();
        for (task, OpenTask { title, merges }) in open {
            let repos = places.of_task(task.as_str()).unwrap_or_default();
            if reader.may_show(MailRoute::NAME, &task, Some(&title), repos).is_err() {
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
            all.extend(Piece::by_day(reader.shown_merges(merges, repos)));
            let read = upto.of(&task);
            let (mut unread, mut asks) = (0, false);
            for (place, piece) in all.iter().filter(|(_, piece)| judge.mail(piece).is_some()) {
                unread += usize::from(place > read);
                asks |= matches!(piece, Piece::Question { waits: true, .. });
            }
            if unread > 0 || asks {
                tasks.push(TaskMail { task, unread, asks });
            }
        }
        Ok(Mail { tasks })
    }
}
