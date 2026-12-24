//! What the daemon asks of a word before it writes it down, and the words it wrote.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use co_core::{Approvals, At, Clock, MemberName, Refusal, TaskId, Way, WordId};
use jiff::{SignedDuration, Timestamp};
use thiserror::Error;

use super::log::{Log, LogError};
use super::{AskRoute, Asked, FormId, Said, ShowRoute, Word};
use crate::answer::{Answer, Asking};
use crate::awaited::{Item, NotListed};
use crate::button::Mark;

/// The most characters the owner types into one form.
pub const LONGEST: usize = 4_000;

/// How many words one browser says within [`WINDOW`]. A stop is written whatever their number.
const MOST: usize = 10;

/// The time the words of a browser are counted over.
const WINDOW: SignedDuration = SignedDuration::from_mins(1);

/// How long an item of the list may be put off.
const FURTHEST: SignedDuration = SignedDuration::from_hours(30 * 24);

/// Where a word came in.
#[derive(Clone, Copy, Debug)]
pub struct Came<'b> {
    /// The browser it was sent from.
    pub browser: &'b str,
    /// The way.
    pub way: Way,
}

/// What a word may name: the owner's list, the members and the tasks as they stand now.
pub trait Company: Send + Sync {
    /// The item with this number on the owner's list; none once it is off.
    fn item(&self, n: u32) -> Option<Item>;

    /// Whether a member of this name is at work.
    fn member(&self, name: &MemberName) -> Result<bool, Refusal>;

    /// Whether the company has workers of this kind.
    fn role(&self, name: &MemberName) -> Result<bool, Refusal>;

    /// Whether the task is open.
    fn open(&self, task: &TaskId) -> Result<bool, Refusal>;

    /// Whether there is such a task, open or closed.
    fn known(&self, task: &TaskId) -> Result<bool, Refusal>;

    /// The session of the team lead at work on the task; none without one, and none for a closed task.
    fn lead(&self, task: &TaskId) -> Result<Option<String>, Refusal>;
}

/// What the owner answered to an item of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answered {
    /// The mark of the item as the owner read it.
    pub mark: Mark,
    /// The answer.
    pub text: String,
    /// When.
    pub at: At,
}

/// Why a word was not written down. None of these repeats what the owner typed.
#[derive(Debug, Error)]
pub enum NotSaid {
    /// The form is empty.
    #[error("the text is empty")]
    Empty,
    /// The text is too long.
    #[error("a text of {0} characters: at most {LONGEST} fit")]
    Long(usize),
    /// The text holds a character that steers a terminal.
    #[error("the text holds a control character")]
    Control,
    /// The text holds a credential.
    #[error("the text holds what looks like a credential, so it was written nowhere")]
    Secret,
    /// The browser said too much at once.
    #[error("{MOST} words a minute from one browser; wait a little")]
    Often,
    /// The item was written anew since the owner read it.
    #[error("item {0} has changed since you read it")]
    Changed(u32),
    /// The item is off the list.
    #[error(transparent)]
    Gone(#[from] NotListed),
    /// No such member is at work.
    #[error("no member {0} is at work")]
    NoMember(MemberName),
    /// There is no such kind of worker.
    #[error("no kind of worker {0}")]
    NoRole(MemberName),
    /// The task is closed, or there is none.
    #[error("{0} is not open")]
    NotOpen(TaskId),
    /// There is no such task.
    #[error("there is no task {0}")]
    NoTask(TaskId),
    /// The time to come back is over already.
    #[error("{0} is over already")]
    Past(At),
    /// The time to come back is too far away.
    #[error("{0} is more than 30 days away")]
    Far(At),
    /// No word has this number.
    #[error("no word {0} is in this Mac's own log: it is no word of the owner's")]
    NoWord(WordId),
    /// The word can't be taken back.
    #[error("{0} can't be taken back")]
    Fixed(WordId),
    /// The form was sent before with something else in it.
    #[error("this form was sent already, as {0}")]
    Sent(WordId),
    /// The item gives no mark.
    #[error("item {n} does not read: {source}")]
    Unread {
        /// The item.
        n: u32,
        /// Why.
        source: serde_json::Error,
    },
    /// The sentence is not the one the owner read.
    #[error("the sentence has changed since you read it")]
    Reworded,
    /// The sentence gives no mark.
    #[error("the sentence gives no mark: {0}")]
    Unmarked(serde_json::Error),
    /// The company's records do not read.
    #[error("{0}")]
    Records(Refusal),
    /// The log does not read.
    #[error("no word is taken or shown: {0}")]
    Closed(String),
    /// The log took no line.
    #[error(transparent)]
    Log(#[from] LogError),
}

impl From<Refusal> for NotSaid {
    fn from(refusal: Refusal) -> NotSaid {
        NotSaid::Records(refusal)
    }
}

/// The owner's words: the only writer of their log.
pub struct Words {
    /// The log, or why it does not read: the daemon serves everything else meanwhile.
    log: Result<Mutex<Log>, String>,
    company: Arc<dyn Company>,
    approvals: Approvals,
    clock: Arc<dyn Clock + Send + Sync>,
}

impl Words {
    /// The words in `folder`, a folder of this Mac's own state, never of the store: who can push to the store could
    /// write a line there.
    pub fn open(
        folder: &Path,
        company: Arc<dyn Company>,
        approvals: Approvals,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> Words {
        let log = Log::open(folder).map(Mutex::new).map_err(|error| {
            tracing::warn!(%error, "the log of the owner's words does not read: none is taken or shown");
            error.to_string()
        });
        Words {
            log,
            company,
            approvals,
            clock,
        }
    }

    /// The word with this number.
    pub fn get(&self, id: WordId) -> Result<Said, NotSaid> {
        self.log()?.get(id).cloned()
    }

    /// Every word, oldest first.
    pub fn all(&self) -> Result<Vec<Said>, NotSaid> {
        Ok(self.log()?.said().to_vec())
    }

    /// The last answer to each item of the owner's list, by the item's number.
    pub fn answers(&self) -> Result<HashMap<u32, Answered>, NotSaid> {
        let log = self.log()?;
        let answers = log.said().iter().filter_map(|said| match &said.word {
            Some(Word::Answer { item, mark, text }) => Some((
                *item,
                Answered {
                    mark: mark.clone(),
                    text: text.clone(),
                    at: said.at,
                },
            )),
            _ => None,
        });
        Ok(answers.collect())
    }

    /// The sentence `word` makes now, with its mark; refused for a word that can't be said.
    pub fn ask(&self, word: Word) -> Result<Asked, NotSaid> {
        let word = word.tidy()?;
        self.asked(&word, &*self.log()?, self.clock.now())
    }

    /// The session of the team lead at work on `task`, as [`Company::lead`] finds it.
    pub(super) fn lead(&self, task: &TaskId) -> Result<Option<String>, Refusal> {
        self.company.lead(task)
    }

    /// Writes down what the owner sent, as it `came` in, with `form`, and answers it with its number; `mark` is that of
    /// the sentence the owner read. The same form sent again answers the word it made, whatever has changed since.
    /// Nothing is written for a word that is refused.
    pub fn say(&self, came: Came<'_>, form: FormId, mark: &Mark, word: Word) -> Result<Said, NotSaid> {
        let word = word.tidy()?;
        let mut log = self.log()?;
        if let Some(said) = log.said().iter().rev().find(|said| said.form == form) {
            return match said.word.as_ref() == Some(&word) && said.browser == came.browser {
                true => Ok(said.clone()),
                false => Err(NotSaid::Sent(said.id)),
            };
        }
        let now = self.clock.now();
        if word != Word::Stop && log.lately(came.browser, now) >= MOST {
            return Err(NotSaid::Often);
        }
        let asked = self.asked(&word, &log, now)?;
        if asked.mark != *mark {
            return Err(NotSaid::Reworded);
        }
        let said = Said {
            id: log.next(),
            form,
            at: now.into(),
            browser: came.browser.to_owned(),
            way: came.way,
            sentence: asked.sentence,
            word: Some(word),
        };
        log.add(said.clone())?;
        Ok(said)
    }

    /// The sentence `word` makes, where nothing it says or names refuses it.
    fn asked(&self, word: &Word, log: &Log, now: Timestamp) -> Result<Asked, NotSaid> {
        let sentence = word.sentence(&self.about(word, log, now)?);
        match self.approvals.split_secret(&sentence) {
            Some(_) => Err(NotSaid::Secret),
            None => Asked::of(word, sentence).map_err(NotSaid::Unmarked),
        }
    }

    /// What `word` answers or takes back, in words, empty for any other; refused where it names something that isn't
    /// there any more.
    fn about(&self, word: &Word, log: &Log, now: Timestamp) -> Result<String, NotSaid> {
        let listed = |n: u32| self.company.item(n).ok_or(NotListed(n));
        match word {
            Word::Answer { item: n, mark, .. } => {
                let item = listed(*n)?;
                let stands = item.mark().map_err(|source| NotSaid::Unread { n: *n, source })?;
                match stands == *mark {
                    true => return Ok(item.what),
                    false => return Err(NotSaid::Changed(*n)),
                }
            }
            Word::Later { item, until } => {
                listed(*item)?;
                let left = Timestamp::from(*until).duration_since(now);
                if left <= SignedDuration::ZERO {
                    return Err(NotSaid::Past(*until));
                }
                if left > FURTHEST {
                    return Err(NotSaid::Far(*until));
                }
            }
            Word::Line { to, .. } => self.member(to)?,
            Word::About { task, .. } if !self.company.known(task)? => return Err(NotSaid::NoTask(task.clone())),
            Word::Assign { member, task } => {
                self.member(member)?;
                self.task(task)?;
            }
            Word::Staff { role, .. } if !self.company.role(role)? => return Err(NotSaid::NoRole(role.clone())),
            Word::Free { task, .. } | Word::Orbit { task, .. } | Word::Pause { task, .. } => self.task(task)?,
            Word::Undo { word } => {
                let said = log.get(*word)?;
                return match said.word.as_ref().is_some_and(Word::undoable) {
                    true => Ok(said.sentence.clone()),
                    false => Err(NotSaid::Fixed(*word)),
                };
            }
            Word::About { .. }
            | Word::Staff { .. }
            | Word::Task { .. }
            | Word::Stop
            | Word::GoOn
            | Word::Quiet { .. } => {}
        }
        Ok(String::new())
    }

    fn member(&self, name: &MemberName) -> Result<(), NotSaid> {
        match self.company.member(name)? {
            true => Ok(()),
            false => Err(NotSaid::NoMember(name.clone())),
        }
    }

    fn task(&self, task: &TaskId) -> Result<(), NotSaid> {
        match self.company.open(task)? {
            true => Ok(()),
            false => Err(NotSaid::NotOpen(task.clone())),
        }
    }

    /// The log. A panic under its lock leaves it whole: a word joins the list only once its line is on disk.
    fn log(&self) -> Result<MutexGuard<'_, Log>, NotSaid> {
        let log = self.log.as_ref().map_err(|why| NotSaid::Closed(why.clone()))?;
        Ok(log.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
    }
}

impl Answer<ShowRoute> for Arc<Words> {
    fn answer(&self, _: &Asking, id: WordId) -> Result<Said, Refusal> {
        self.get(id).map_err(|e| Refusal::new(e.to_string()))
    }
}

impl Log {
    fn get(&self, id: WordId) -> Result<&Said, NotSaid> {
        self.said().iter().find(|said| said.id == id).ok_or(NotSaid::NoWord(id))
    }

    /// How many words `browser` said within the last [`WINDOW`].
    fn lately(&self, browser: &str, now: Timestamp) -> usize {
        self.said()
            .iter()
            .rev()
            .take_while(|said| now.duration_since(said.at.into()) < WINDOW)
            .filter(|said| said.browser == browser)
            .count()
    }
}

impl Word {
    /// The word with its text as it is kept: without white space around it, each line ended by `\n` alone.
    fn tidy(mut self) -> Result<Word, NotSaid> {
        if let Word::Answer { text, .. } | Word::Task { text } | Word::Line { text, .. } | Word::About { text, .. } =
            &mut self
        {
            *text = text.trim().replace("\r\n", "\n");
            if text.is_empty() {
                return Err(NotSaid::Empty);
            }
            let long = text.chars().count();
            if long > LONGEST {
                return Err(NotSaid::Long(long));
            }
            if text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\t')) {
                return Err(NotSaid::Control);
            }
        }
        Ok(self)
    }
}

impl Answer<AskRoute> for Arc<Words> {
    fn answer(&self, _: &Asking, word: Word) -> Result<Asked, Refusal> {
        self.ask(word).map_err(|e| Refusal::new(e.to_string()))
    }
}
