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
    message::{
        Kept,
        Message,
    },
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
        let text = Kept::hide(text, self.hidden(kept));
        let named = self.closed.each_named(&text).find(|task| !self.is_of(task));
        match named.cloned() {
            Some(task) => Err(task),
            None => Ok(text),
        }
    }

    /// What the owner was asked before `decision`, in the words of whoever asked; else the task with whose members it stays. None
    /// where nobody kept a question.
    pub fn question(&self, decision: &Decision) -> Option<Result<String, TaskId>> {
        let question = decision.question.as_ref()?;
        let of = question.task.iter().map(TaskId::as_str);
        Some(match self.kept_from(of.chain(decision.task.as_deref())) {
            Some(task) => Err(task),
            None => self.reads(&question.text, &question.kept),
        })
    }

    /// Those of `kept` that this reader may not have.
    pub(crate) fn hidden<'k>(&self, kept: &'k [Kept]) -> impl Iterator<Item = &'k Kept> {
        kept.iter()
            .filter(|kept| self.kept_from([kept.task.as_str()]).is_some())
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
    /// The task with whose members the question stays; there is none then.
    pub question_kept_by: Option<TaskId>,
    /// The decision's own words, with a mark in the place of what the reader may not have.
    pub words: String,
    /// The owner's words: the whole message, or the line of an intake that copies them.
    pub text: String,
    /// The task with whose members the rest stays; `text` is then [`Texts::words`] alone.
    pub kept_by: Option<TaskId>,
    /// Whether a mark stands in the question or in the owner's words in the place of a part.
    pub is_cut: bool,
}

impl Texts {
    /// Whether the reader has all of them.
    pub fn is_whole(&self) -> bool {
        self.kept_by.is_none() && self.question_kept_by.is_none() && !self.is_cut
    }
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
        let question = reader.question(decision);
        let words = self.words(decision, reader);
        let (question, question_kept_by) = match question.transpose() {
            Ok(question) => (question, None),
            Err(task) => (None, Some(task)),
        };
        let (text, kept_by) = match self.text(decision, tasks, reader) {
            Ok(text) => (text, None),
            Err(task) => (words.clone(), Some(task)),
        };
        let message = self.message_of(decision).map(|message| &message.kept);
        let asked = decision.question.as_ref().map(|asked| &asked.kept);
        let mut marked = message.into_iter().chain(asked).flatten();
        let is_cut = marked.any(|kept| reader.kept_from([kept.task.as_str()]).is_some());
        Texts {
            question,
            question_kept_by,
            words,
            text,
            kept_by,
            is_cut,
        }
    }

    /// The words of `decision` as `reader` may have them: a later decision may have marked a part of them.
    pub fn words(&self, decision: &Decision, reader: &Reader<'_>) -> String {
        match self.message_of(decision) {
            Some(message) => message.words_for(&decision.words, reader),
            None => decision.words.clone(),
        }
    }

    /// The closed task with whose members `message` stays, where `reader` is none of them: one decision on it that was recorded
    /// there, or that cites a line of it, is enough.
    pub fn stays_with(&self, message: &Message, reader: &Reader<'_>) -> Option<TaskId> {
        let on = self.on_message(&message.id);
        reader.kept_from(on.flat_map(|decision| {
            let own = decision.task.as_deref().into_iter();
            own.chain(decision.source.task())
        }))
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
                let kept_by = self.stays_with(message, reader);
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
