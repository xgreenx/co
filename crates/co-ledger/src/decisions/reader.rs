//! Who reads the owner's texts, and what of them stays with the members of a task.

use std::{
    cell::{
        OnceCell,
        RefCell,
    },
    collections::HashMap,
    fmt,
};

use co_core::{
    ClosedTasks,
    Refusal,
    TaskId,
};
use co_store::{
    roster::{
        Directory,
        Session,
    },
    store::ReadStore,
    task::{
        Listing,
        Tasks,
    },
};

use super::{
    Decision,
    Ledger,
    Saying,
    Source,
    message::Kept,
};

/// Who reads the owner's texts: the one answer to which tasks' words this reader may have, of those that stay with their
/// members.
pub struct Reader<'r> {
    closed: ClosedTasks,
    who: Who<'r>,
    /// What the owner said in each file that a text was looked for in, by its path: many decisions cite one file.
    sayings: RefCell<HashMap<String, Vec<Saying>>>,
}

enum Who<'r> {
    /// Somebody of whom nothing is known, such as each of those that one message goes to.
    Anybody,
    /// The members of one task.
    Members(&'r TaskId),
    /// One member.
    Member {
        store: &'r ReadStore,
        session: &'r Session,
        /// The tasks and members, read at the first text that names a closed task.
        staffed: OnceCell<Option<Box<(Listing, Directory)>>>,
    },
}

impl<'r> Reader<'r> {
    /// The owner, who reads everything.
    pub fn owner() -> Reader<'static> {
        Reader::anybody(ClosedTasks::default())
    }

    /// Anybody, who reads nothing that stays with the members of a task of `closed`.
    pub fn anybody(closed: ClosedTasks) -> Reader<'static> {
        Reader::of(Who::Anybody, closed)
    }

    /// The members of `task`.
    pub fn members(task: &'r TaskId, closed: ClosedTasks) -> Reader<'r> {
        Reader::of(Who::Members(task), closed)
    }

    /// The member that `session` is, by the tasks and the staff of `store`.
    pub fn member(
        store: &'r ReadStore,
        session: &'r Session,
        closed: ClosedTasks,
    ) -> Reader<'r> {
        let who = Who::Member {
            store,
            session,
            staffed: OnceCell::new(),
        };
        Reader::of(who, closed)
    }

    fn of(who: Who<'r>, closed: ClosedTasks) -> Reader<'r> {
        Reader {
            closed,
            who,
            sayings: RefCell::default(),
        }
    }

    /// The line of `tasks` that `source` cites for `words`, as [`Source::said`] gives it. Each file is read once.
    fn said(
        &self,
        (source, words): (&Source, &str),
        tasks: &(impl Tasks + ?Sized),
    ) -> Result<String, Refusal> {
        let Some(cited) = source.cited()? else {
            return Ok(words.to_owned());
        };
        let mut read = self.sayings.borrow_mut();
        if !read.contains_key(cited) {
            read.insert(cited.to_owned(), Saying::all(&tasks.text_at(cited)?));
        }
        let sayings = read.get(cited).map_or(&[][..], Vec::as_slice);
        Ok(source.said_in(sayings, words))
    }

    /// The task of `tasks` whose words this reader may not have.
    pub(crate) fn kept_from<'t>(
        &self,
        tasks: impl IntoIterator<Item = &'t str>,
    ) -> Option<TaskId> {
        let closed = |task: &str| self.closed.ids().find(|id| id.as_str() == task);
        let mut kept = tasks.into_iter().filter_map(closed);
        kept.find(|task| !self.is_of(task)).cloned()
    }

    /// `text` with a mark in the place of each part of `kept` that this reader may not have. Refused, with the task, where
    /// what is left still names one whose words they may not have.
    pub fn reads(&self, text: &str, kept: &[Kept]) -> Result<String, TaskId> {
        let hidden = kept.iter().filter(|kept| !self.may_read(&kept.task));
        let text = Kept::hide(text, hidden);
        let named = self.closed.each_named(&text).find(|task| !self.is_of(task));
        match named.cloned() {
            Some(task) => Err(task),
            None => Ok(text),
        }
    }

    fn may_read(&self, task: &TaskId) -> bool {
        self.kept_from([task.as_str()]).is_none()
    }

    /// Whether the reader is a member of the closed `task`. Where the members do not read, nobody is.
    fn is_of(&self, task: &TaskId) -> bool {
        match &self.who {
            Who::Anybody => false,
            Who::Members(of) => *of == task,
            Who::Member {
                store,
                session,
                staffed,
            } => {
                let staffed = staffed.get_or_init(|| {
                    let read = || {
                        let tasks = store.tasks()?;
                        let roster = store.roster().map_err(Refusal::of)?;
                        let directory = Directory::of(tasks.iter(), &roster);
                        Ok::<_, Refusal>(Box::new((tasks, directory)))
                    };
                    let read = read().inspect_err(
                        |error| tracing::warn!(%error, "co_ledger::decisions: who is on a closed task does not read"),
                    );
                    read.ok()
                });
                staffed.as_ref().is_some_and(|staffed| {
                    let (tasks, directory) = &**staffed;
                    let mut tasks = tasks.iter();
                    tasks
                        .find(|one| one.id == task.as_str())
                        .is_some_and(|one| directory.shows(one, session, &self.closed))
                })
            }
        }
    }
}

/// What a reader may have of the texts behind a decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Texts {
    /// What the owner was asked, in the words of whoever asked.
    pub question: Option<String>,
    /// The owner's words: the whole message, or the line of an intake that copies them.
    pub text: String,
    /// The task with whose members the rest stays; `text` is then the decision's own recorded words alone.
    pub kept_by: Option<TaskId>,
}

impl fmt::Display for Texts {
    /// That the rest stays with a task's members; empty where the reader has all.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kept_by {
            Some(task) => write!(f, "the rest stays with the members of {task}"),
            None => Ok(()),
        }
    }
}

impl Ledger {
    /// What `reader` may have of the texts behind `decision`: the question, the message, and the line of `tasks` that it
    /// cites. A message stays with a task's members as soon as one decision on it was recorded there.
    pub fn texts(
        &self,
        decision: &Decision,
        tasks: &(impl Tasks + ?Sized),
        reader: &Reader<'_>,
    ) -> Texts {
        let (text, question) = (
            self.text(decision, tasks, reader),
            decision.question.as_ref().map(|question| {
                let of = question.task.iter().map(TaskId::as_str);
                match reader.kept_from(of.chain(decision.task.as_deref())) {
                    Some(task) => Err(task),
                    None => reader.reads(&question.text, &question.kept),
                }
            }),
        );
        match (text, question.transpose()) {
            (Ok(text), Ok(question)) => Texts {
                question,
                text,
                kept_by: None,
            },
            (Ok(text), Err(task)) => Texts {
                question: None,
                text,
                kept_by: Some(task),
            },
            (Err(task), _) => Texts {
                question: None,
                text: decision.words.clone(),
                kept_by: Some(task),
            },
        }
    }

    /// The owner's words behind `decision` for `reader`; else the task with whose members they stay.
    fn text(
        &self,
        decision: &Decision,
        tasks: &(impl Tasks + ?Sized),
        reader: &Reader<'_>,
    ) -> Result<String, TaskId> {
        let own = decision.task.as_deref();
        let (text, kept, kept_by) = match (self.message_of(decision), &decision.word) {
            (Some(message), _) => {
                let on = self.on_message(&message.id);
                let of = on.filter_map(|decision| decision.task.as_deref());
                let kept_by = reader.kept_from(of);
                (message.text.clone(), message.kept.as_slice(), kept_by)
            }
            (None, Some(word)) => (
                word.way.tell(&word.sentence),
                &[][..],
                reader.kept_from(own),
            ),
            (None, None) => {
                let (source, words) = (&decision.source, &decision.words);
                let line = reader.said((source, words), tasks).unwrap_or_else(|error| {
                    tracing::warn!(id = %decision.id, %error, "co_ledger::decisions: the line of a decision does not read");
                    words.clone()
                });
                let of = own.into_iter().chain(source.task());
                (line, &[][..], reader.kept_from(of))
            }
        };
        match kept_by {
            Some(task) => Err(task),
            None => reader.reads(&text, kept),
        }
    }
}
