//! What people handed to the team in a chat and what each was answered, in a file of the daemon's own.

use std::{
    collections::BTreeSet,
    fs,
    io::{
        self,
        ErrorKind,
    },
    mem,
    path::{
        Path,
        PathBuf,
    },
    sync::Mutex,
};

use co_core::{
    At,
    ChatMessage,
    ChatPerson,
    ChatTaskId,
    Chatted,
    Refusal,
    Refuses,
    Replace as _,
    SlackTime,
    TaskId,
    Whole as _,
};
use co_messages::files::Sum;
use co_slack::{
    Asked,
    Cancelled,
    Cancels,
    ChatContext,
    ChatTask,
    ChatWords,
    Handover,
    News,
    NewsId,
    NewsKind,
    QuestionNewsKind,
    Seen,
    SlackSettings,
    TalkBefore,
    TaskNews,
    TaskNewsKind,
    TeamQuestion,
    Threaded,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    news::{
        Happened,
        Work,
    },
    posted::{
        Keeps,
        Posted,
    },
    questions::{
        Question,
        QuestionEnd,
    },
};

/// Its name in the daemon's folder.
const FILE: &str = "slack.json";
/// The version of the file that this co writes and reads.
const VERSION: u32 = 1;
/// How long an entry is kept that nothing waits for.
const KEPT: SignedDuration = SignedDuration::from_hours(30 * 24);
/// The highest number the count goes on from. No company reaches it, and what counts on from it ends far below
/// [`u32::MAX`].
const HIGHEST: u32 = u32::MAX / 2;
/// The span whose tasks count against a day's.
const DAY: SignedDuration = SignedDuration::from_hours(24);

/// A message somebody handed in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Given {
    /// Its number, by which a task is named until it is open.
    pub id: ChatTaskId,
    /// When it came.
    pub at: At,
    /// The message.
    pub message: ChatMessage,
    /// The first message of its thread.
    pub thread: ChatMessage,
    /// Who wrote it.
    pub from: ChatPerson,
    /// Its words; none where they were refused.
    pub words: Option<ChatWords>,
    /// What it was answered, and is again however often it comes, until it is forgotten.
    pub answer: Handover,
    /// Whether the manager hears by it that the day is full: of a day's messages refused as one task too many, the
    /// first.
    pub tells_full: bool,
    /// What was said before it; none where it was refused.
    #[serde(flatten)]
    pub context: ChatContext,
    /// Its files; none where it was refused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Posted>,
}

impl Given {
    /// The talk before it.
    fn talk(&self) -> TalkBefore {
        TalkBefore {
            message: self.message.clone(),
            thread: self.thread.clone(),
        }
    }

    /// `kind` as news for its thread.
    pub fn news(&self, kind: TaskNewsKind) -> TaskNews {
        TaskNews {
            thread: self.thread.clone(),
            from: self.from.clone(),
            kind,
        }
    }
}

/// How the team ends a task that is not open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeamEnd {
    /// It is done already.
    Done,
    /// Nobody takes it on.
    Dropped,
}

impl TeamEnd {
    /// What the task's thread hears.
    fn news(self) -> TaskNewsKind {
        match self {
            TeamEnd::Done => TaskNewsKind::Done,
            TeamEnd::Dropped => TaskNewsKind::Dropped,
        }
    }
}

/// Somebody's wish that a task ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cancel {
    /// Its number.
    pub id: ChatTaskId,
    /// When it came.
    pub at: At,
    /// The message that gave the task.
    pub task: ChatMessage,
    /// Who wants it; none where the team ended it.
    pub by: Option<ChatPerson>,
}

/// Something the application is told.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Told {
    /// Its number, from the same count as the messages'; none while its task is kept back and nobody heard it.
    pub id: Option<NewsId>,
    /// When it happened.
    pub at: At,
    /// What is told.
    pub what: NewsKind,
}

impl Told {
    /// Whether it tells of a pull request of a task.
    fn is_of_request(&self) -> bool {
        matches!(
            &self.what,
            NewsKind::Task(TaskNews {
                kind: TaskNewsKind::RequestOpened { .. }
                    | TaskNewsKind::RequestMerged { .. },
                ..
            })
        )
    }

    /// Whether it waits for the release of a task whose thread is one of `held`. An answer in such a thread does.
    fn is_withheld(&self, held: &[ChatMessage]) -> bool {
        match &self.what {
            NewsKind::Task(news) => {
                news.kind.waits_for_release() && held.contains(&news.thread)
            }
            NewsKind::Question(news) => held.contains(&news.thread),
            NewsKind::Forget { .. } => false,
        }
    }
}

/// What words and their files are judged by, and where the files are kept.
#[derive(Clone, Copy)]
pub struct Terms<'t> {
    /// Who may give tasks, how long one is, and how many a day has.
    pub settings: &'t SlackSettings,
    /// The store of the files, and the patterns of a credential, which no task may hold.
    pub keeps: Keeps<'t>,
}

/// A task of the store that took a message of a chat. One that took several stands once for each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    /// Its id.
    pub id: TaskId,
    /// Whether it still is.
    pub open: bool,
    /// Where it came from.
    pub chatted: Chatted,
    /// What is still to be done of the work its message gave.
    pub work: Work,
    /// When that work opened again last, after it was over.
    pub reopened: Option<At>,
    /// Whether it is kept back from the chat.
    pub kept_back: bool,
}

impl Opened {
    /// The rows that still do the work of its message, as `T-0001/Menu`; the task alone where none is named or left.
    pub fn named(&self) -> String {
        match &self.work {
            Work::Rows(rows) if !rows.is_empty() => {
                let rows = rows.iter().map(|row| format!("{}/{row}", self.id));
                rows.collect::<Vec<_>>().join(", ")
            }
            Work::Rows(_) | Work::Task | Work::Unnamed => self.id.to_string(),
        }
    }
}

/// What went on of forgotten messages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Forgotten {
    /// The numbers under which their words may have gone to the team, each with the time from which its messages hold
    /// them.
    pub passed_on: Vec<(ChatTaskId, At)>,
    /// The files that no entry names any more.
    pub files: BTreeSet<Sum>,
}

/// All that was handed in or told, and is kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Handed {
    v: u32,
    /// The highest number ever given, which none gets again.
    last: u32,
    given: Vec<Given>,
    cancelled: Vec<Cancel>,
    told: Vec<Told>,
    /// Each question that came, in its order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    asked: Vec<Question>,
    /// The name of each message that is forgotten, once, and its thread where that is known, without a word of it. Slack
    /// may show it still, so nothing that rests on one is kept again. They stay for good.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    forgotten: BTreeSet<Threaded>,
}

impl Default for Handed {
    fn default() -> Handed {
        Handed {
            v: VERSION,
            last: 0,
            given: Vec::new(),
            cancelled: Vec::new(),
            told: Vec::new(),
            asked: Vec::new(),
            forgotten: BTreeSet::new(),
        }
    }
}

impl Handed {
    /// Each message that came, in its order.
    pub fn given(&self) -> &[Given] {
        &self.given
    }

    /// Each wish that a task ends, in its order.
    pub fn cancelled(&self) -> &[Cancel] {
        &self.cancelled
    }

    /// Each question that came, in its order.
    pub fn asked(&self) -> &[Question] {
        &self.asked
    }

    /// The files that what was handed in names.
    pub fn files(&self) -> BTreeSet<Sum> {
        let given = self.given.iter().flat_map(|given| &given.files);
        let asked = self.asked.iter().flat_map(Question::files);
        given
            .chain(asked)
            .filter_map(Posted::sum)
            .cloned()
            .collect()
    }

    /// The question `id`, which the team has not ended; refused for a task's number and one that is unknown.
    pub fn question(&self, id: ChatTaskId) -> Result<&Question, Refusal> {
        if self.given.iter().any(|given| given.id == id) {
            return Err(Refusal::new(format!("{id} is a task, no question.")));
        }
        self.asked
            .iter()
            .find(|question| question.id == id)
            .ok_or_else(|| Refusal::new(format!("nobody asked {id} in a chat.")))?
            .open()
    }

    /// Takes the question `ask` at `now`, or refuses it, by `terms`. A forgotten message gets no answer, and
    /// nothing of it is kept. One that came before is answered as it was. Its files are stored first: where that fails,
    /// nothing is taken.
    pub fn ask(
        &mut self,
        ask: &TeamQuestion,
        terms: Terms<'_>,
        now: At,
    ) -> Result<Option<Asked>, Refusal> {
        if self.is_forgotten(&ask.message) {
            return Ok(None);
        }
        if let Some(before) = self
            .asked
            .iter()
            .find(|question| question.message == ask.message)
        {
            return Ok(Some(before.answer.clone()));
        }
        let mut judged = terms.judge(ask, &self.asked, now);
        if let Ok(said) = &mut judged {
            let talk = TalkBefore {
                message: ask.message.clone(),
                thread: ask.thread.clone(),
            };
            let rests = self.is_talk_forgotten(&talk) && said.context.forget();
            let files = ask.files.iter().filter(|file| !(rests && file.earlier));
            let files: Vec<_> = files.cloned().collect();
            said.files = terms.keeps.keep(&files)?;
            said.context
                .forget_copies(|message| self.is_forgotten(message));
        }
        let question = Question::of(self.next(), ask, judged, now);
        let answer = question.answer.clone();
        self.asked.push(question);
        Ok(Some(answer))
    }

    /// Ends the question `id` as `kind` says; its thread hears it at `now`.
    pub fn answer(
        &mut self,
        id: ChatTaskId,
        kind: QuestionNewsKind,
        now: At,
    ) -> Result<(), Refusal> {
        let end = match kind {
            QuestionNewsKind::Answered { .. } => QuestionEnd::Answered,
            QuestionNewsKind::Declined => QuestionEnd::Dropped,
        };
        let news = self.question(id)?.news(kind);
        for question in self.asked.iter_mut().filter(|question| question.id == id) {
            question.end = Some(end);
        }
        self.announce(NewsKind::Question(news), now);
        Ok(())
    }

    /// Gives no number up to `last` from now on.
    pub fn count_from(&mut self, last: u32) {
        self.last = self.last.max(last);
    }

    fn next(&mut self) -> ChatTaskId {
        let id = ChatTaskId::after(self.last);
        self.last = id.number();
        id
    }

    fn next_news(&mut self) -> NewsId {
        NewsId(self.next().number().into())
    }

    /// Whether `message` is forgotten.
    pub fn is_forgotten(&self, message: &ChatMessage) -> bool {
        self.forgotten.iter().any(|one| one.message == *message)
    }

    /// When the thread of `named` began, by what was handed in, else by the link that names it. A link may be wrong: where
    /// one before named another thread, or this one names none, the thread is unknown.
    fn thread_of(&self, named: &Threaded) -> Option<SlackTime> {
        let message = &named.message;
        let given = self
            .given
            .iter()
            .map(|given| (&given.message, &given.thread));
        let asked = self
            .asked
            .iter()
            .map(|question| (&question.message, &question.thread));
        let held = given.chain(asked).find(|(held, _)| *held == message);
        if let Some((_, ChatMessage::Slack { time, .. })) = held {
            return Some(*time);
        }
        let before = self.forgotten.iter().find(|one| one.message == *message);
        match before.and_then(|one| one.thread) {
            Some(before) => named.thread.filter(|thread| *thread == before),
            None => named.thread,
        }
    }

    /// Whether somebody cancelled the task that `message` gave.
    fn is_cancelled(&self, message: &ChatMessage) -> bool {
        self.cancelled.iter().any(|cancel| cancel.task == *message)
    }

    /// The task given in `thread` that waits for the store, or waited.
    fn task_in(&self, thread: &ChatMessage) -> Option<&Given> {
        let mut tasks = self
            .given
            .iter()
            .filter(|given| given.answer == Handover::Taken);
        tasks.find(|given| given.thread == *thread)
    }

    /// The last message of `thread` that went to the team with what was said before it.
    fn last_in(&self, thread: &ChatMessage) -> Option<&Given> {
        let mut went = self.given.iter().filter(|given| {
            given.thread == *thread
                && matches!(given.answer, Handover::Taken | Handover::Added { .. })
                && matches!(given.context.seen, Seen::Thread | Seen::Place)
        });
        went.next_back()
    }

    /// Whether a message of `talk` is forgotten.
    pub fn is_talk_forgotten(&self, talk: &TalkBefore) -> bool {
        self.forgotten.iter().any(|message| message.stood_in(talk))
    }

    /// The number of the task that `given` adds to.
    pub fn task_of(&self, given: &Given) -> Option<ChatTaskId> {
        self.task_in(&given.thread).map(|task| task.id)
    }

    /// Takes `task` at `now`, or refuses it, by `terms` and the tasks that are `opened`. A forgotten message gets no
    /// answer, and nothing of it is kept. One that came before is answered as it was. Its files are stored first: where
    /// that fails, nothing is taken.
    pub fn take(
        &mut self,
        task: &ChatTask,
        terms: Terms<'_>,
        opened: &[Opened],
        now: At,
    ) -> Result<Option<Handover>, Refusal> {
        if self.is_forgotten(&task.message) {
            return Ok(None);
        }
        if let Some(given) = self
            .given
            .iter()
            .find(|given| given.message == task.message)
        {
            return Ok(Some(given.answer.clone()));
        }
        if opened
            .iter()
            .any(|opened| opened.chatted.message == task.message)
        {
            return Ok(Some(Handover::Taken));
        }
        let answer = self.judge(task, terms, opened, now);
        let is_kept = matches!(answer, Handover::Taken | Handover::Added { .. });
        let files = match is_kept {
            true => terms.keeps.keep(&task.files)?,
            false => Vec::new(),
        };
        let mut context = match is_kept {
            true => task.context.clone(),
            false => ChatContext::default(),
        };
        let talk = TalkBefore {
            message: task.message.clone(),
            thread: task.thread.clone(),
        };
        if self.is_talk_forgotten(&talk) {
            context.forget();
        }
        context.forget_copies(|message| self.is_forgotten(message));
        // What stands before the last words that went to the team with their thread, it has.
        if let (Handover::Added { .. }, Seen::Thread, Some(last)) =
            (&answer, context.seen, self.last_in(&task.thread))
        {
            context = context.since(&last.message, last.id);
        }
        let tells_full = answer == Handover::TooMany
            && !self.within_a_day(now).any(|before| before.tells_full);
        let id = self.next();
        self.given.push(Given {
            id,
            at: now,
            message: task.message.clone(),
            thread: task.thread.clone(),
            from: task.by.person.clone(),
            words: is_kept.then(|| task.words.clone()),
            answer: answer.clone(),
            tells_full,
            context: context.kept(terms.keeps.approvals),
            files,
        });
        Ok(Some(answer))
    }

    fn judge(
        &self,
        task: &ChatTask,
        terms: Terms<'_>,
        opened: &[Opened],
        now: At,
    ) -> Handover {
        let Terms { settings, keeps } = terms;
        if !task.by.gives_tasks(settings) {
            return Handover::NoRight;
        }
        if task.words.hold_secret(keeps.approvals) {
            return Handover::Credential;
        }
        let most = settings.limits.task_characters.get();
        if task.words.characters() > most {
            return Handover::TooLong { most };
        }
        if let Some(there) = opened
            .iter()
            .find(|opened| opened.chatted.thread == task.thread)
        {
            return match there.open {
                true => Handover::Added {
                    id: Some(there.id.clone()),
                },
                false => Handover::Over,
            };
        }
        if let Some(there) = self.task_in(&task.thread) {
            return match self.is_cancelled(&there.message) {
                true => Handover::Over,
                false => Handover::Added { id: None },
            };
        }
        let today = self
            .within_a_day(now)
            .filter(|given| given.answer == Handover::Taken);
        match today.count() < settings.limits.tasks_a_day.get() as usize {
            true => Handover::Taken,
            false => Handover::TooMany,
        }
    }

    /// What came within the day that ends with `now`.
    fn within_a_day(&self, now: At) -> impl Iterator<Item = &Given> {
        let since = Timestamp::from(now) - DAY;
        self.given
            .iter()
            .filter(move |given| Timestamp::from(given.at) > since)
    }

    /// Ends the task that `cancels` names by any message of its thread, or says why not. The same wish of the same
    /// person is answered as it was, until the work opens again.
    pub fn cancel(
        &mut self,
        cancels: &Cancels,
        settings: &SlackSettings,
        opened: &[Opened],
        now: At,
    ) -> Cancelled {
        let named = self
            .given
            .iter()
            .find(|given| given.message == cancels.task);
        let thread = named.map_or(&cancels.task, |given| &given.thread);
        let there = opened.iter().find(|opened| {
            opened.chatted.message == cancels.task || opened.chatted.thread == *thread
        });
        let (task, from) = match (there, self.task_in(thread)) {
            (Some(Opened { chatted, .. }), _) => (chatted.message.clone(), &chatted.from),
            (None, Some(given)) => (given.message.clone(), &given.from),
            (None, None) => return Cancelled::Unknown,
        };
        if cancels.by.person != *from && !cancels.by.gives_tasks(settings) {
            return Cancelled::NotTheirs;
        }
        // A wish from before the work opened again ended what was over then.
        let reopened = there.and_then(|there| there.reopened);
        let holds = |cancel: &&Cancel| {
            cancel.task == task && reopened.is_none_or(|again| cancel.at >= again)
        };
        if let Some(cancel) = self.cancelled.iter().find(holds) {
            return match cancel.by.as_ref() == Some(&cancels.by.person) {
                true => Cancelled::Cancelled,
                false => Cancelled::Ended,
            };
        }
        if there.is_some_and(|there| !there.open || there.work.is_over()) {
            return Cancelled::Ended;
        }
        let id = self.next();
        self.cancelled.push(Cancel {
            id,
            at: now,
            task,
            by: Some(cancels.by.person.clone()),
        });
        Cancelled::Cancelled
    }

    /// What was added to the task `task` before it was open, in its order.
    pub fn added_to(&self, task: &Given) -> impl Iterator<Item = &Given> {
        self.given.iter().filter(|given| {
            given.answer == Handover::Added { id: None } && given.thread == task.thread
        })
    }

    /// Whether `given` is a task that waits for the team: none of `opened` came of it, and nobody ended or cancelled it.
    pub fn waits(&self, given: &Given, opened: &[Opened]) -> bool {
        given.answer == Handover::Taken
            && !self.is_cancelled(&given.message)
            && !opened
                .iter()
                .any(|opened| opened.chatted.message == given.message)
    }

    /// The task `id`, over or not; refused for one that is no task or is unknown.
    pub fn task(&self, id: ChatTaskId) -> Result<&Given, Refusal> {
        if self.asked.iter().any(|question| question.id == id) {
            return Err(Refusal::new(format!("{id} is a question, no task.")));
        }
        let given = self
            .given
            .iter()
            .find(|given| given.id == id)
            .ok_or_else(|| Refusal::new(format!("nobody gave {id} in a chat.")))?;
        if given.answer != Handover::Taken {
            return Err(Refusal::new(format!("{id} is no task of its own.")));
        }
        Ok(given)
    }

    /// The task `id`, as [`Handed::task`] finds it; refused for one that is cancelled or has ended.
    pub fn waiting(&self, id: ChatTaskId) -> Result<&Given, Refusal> {
        let given = self.task(id)?;
        match self
            .cancelled
            .iter()
            .find(|cancel| cancel.task == given.message)
        {
            None => Ok(given),
            Some(Cancel { by: Some(_), .. }) => Err(Refusal::new(format!(
                "{id} is cancelled: whoever gave it wants it no more."
            ))),
            Some(Cancel { by: None, .. }) => {
                Err(Refusal::new(format!("{id} has ended: the team closed it.")))
            }
        }
    }

    /// Ends the task `id`, which is not open, on the team's side as `end` says; its thread hears it at `now`.
    pub fn end_task(
        &mut self,
        id: ChatTaskId,
        end: TeamEnd,
        now: At,
    ) -> Result<(), Refusal> {
        let given = self.waiting(id)?;
        let (task, news) = (given.message.clone(), given.news(end.news()));
        let id = self.next();
        self.cancelled.push(Cancel {
            id,
            at: now,
            task,
            by: None,
        });
        self.announce(NewsKind::Task(news), now);
        Ok(())
    }

    /// Has the application told of `what`, which happened at `at`.
    pub fn announce(&mut self, what: NewsKind, at: At) {
        let id = Some(self.next_news());
        self.told.push(Told { id, at, what });
    }

    /// Lets go of the words and the files of each of `messages`, and of each talk before a message that one of them
    /// stood in, and of each copy of one that was passed on, and has the application forget it. Nothing that rests on one
    /// is kept from now on. Of what went on, an addition goes under its own number, and under its task's each time that
    /// comes again.
    pub fn forget(
        &mut self,
        messages: impl IntoIterator<Item = Threaded>,
        now: At,
    ) -> Forgotten {
        let named = self.files();
        let mut passed_on = Vec::new();
        for mut forgotten in messages {
            forgotten.thread = self.thread_of(&forgotten);
            let message = forgotten.message.clone();
            let added = self.given.iter().filter(|given| {
                given.message == message && given.answer == Handover::Added { id: None }
            });
            passed_on
                .extend(added.filter_map(|given| Some((self.task_of(given)?, given.at))));
            for given in self
                .given
                .iter_mut()
                .filter(|given| given.message == message)
            {
                given.words = None;
                given.context = ChatContext::default();
                given.files.clear();
                if matches!(given.answer, Handover::Taken | Handover::Added { .. }) {
                    passed_on.push((given.id, given.at));
                }
            }
            let quoting: BTreeSet<ChatTaskId> = self
                .given
                .iter_mut()
                .filter_map(|given| {
                    let rests =
                        forgotten.stood_in(&given.talk()) && given.context.forget();
                    let copied = given.context.forget_copies(|one| *one == message);
                    (rests || copied).then_some(given.id)
                })
                .collect();
            for given in self
                .given
                .iter()
                .filter(|given| quoting.contains(&given.id))
            {
                let task = match given.answer {
                    Handover::Added { id: None } => self.task_of(given),
                    _ => None,
                };
                passed_on.push((given.id, given.at));
                passed_on.extend(task.map(|task| (task, given.at)));
            }
            for question in self
                .asked
                .iter_mut()
                .filter(|question| question.message == message)
            {
                question.said = None;
                if question.waits() {
                    question.end = Some(QuestionEnd::Forgotten);
                }
                if question.answer == Asked::Taken {
                    passed_on.push((question.id, question.at));
                }
            }
            for question in &mut self.asked {
                if question.forget_before(&forgotten) {
                    passed_on.push((question.id, question.at));
                }
            }
            // An answer that the application did not hear yet is not said.
            self.told.retain(|told| {
                !matches!(&told.what, NewsKind::Question(news) if news.question == message)
            });
            self.forgotten.retain(|one| one.message != message);
            self.forgotten.insert(forgotten);
            self.announce(NewsKind::Forget { message }, now);
        }
        Forgotten {
            passed_on,
            files: &named - &self.files(),
        }
    }

    /// What `co task new` writes of the task `id`; refused for one that is no task, is cancelled or is unknown.
    pub fn chatted(&self, id: ChatTaskId) -> Result<Chatted, Refusal> {
        let given = self.waiting(id)?;
        Ok(Chatted {
            message: given.message.clone(),
            thread: given.thread.clone(),
            from: given.from.clone(),
            row: None,
        })
    }

    /// The news after `after`, once each thing that `happened` within [`KEPT`] of `now` has its number. What is older
    /// has none, so nothing that was let go is told again. An `after` that was never given here comes from a file that is
    /// gone: the count goes on from it, and what that file held is told once more rather than never. In a thread of
    /// `held`, whose tasks are kept back, what waits for the release loses its number, and gets a new one after it. A
    /// request that nobody heard of and that is not in `happened` is let go: its thread is not to hear of it.
    pub fn tell(
        &mut self,
        happened: &[Happened],
        held: &[ChatMessage],
        after: Option<NewsId>,
        now: At,
    ) -> Vec<News> {
        let old = |at: At| Timestamp::from(at) + KEPT < Timestamp::from(now);
        self.told.retain(|told| !old(told.at));
        let heard = after.and_then(|after| u32::try_from(after.0).ok());
        if let Some(heard) = heard.filter(|heard| *heard <= HIGHEST && *heard > self.last)
        {
            self.count_from(heard);
            // What this file numbered so far lies below what was heard from the one before it: it gets new numbers.
            for told in &mut self.told {
                told.id = None;
            }
        }
        for Happened { at, news } in happened.iter().filter(|happened| !old(happened.at))
        {
            let what = NewsKind::Task(news.clone());
            if self
                .told
                .iter()
                .all(|told| told.at != *at || told.what != what)
            {
                self.announce(what, *at);
            }
        }
        let is_heard = |id: NewsId| after.is_some_and(|after| id <= after);
        self.told.retain(|told| {
            told.id.is_some_and(is_heard)
                || !told.is_of_request()
                || happened.iter().any(|happened| {
                    told.at == happened.at
                        && matches!(&told.what, NewsKind::Task(news) if *news == happened.news)
                })
        });
        let mut told = mem::take(&mut self.told);
        for told in told
            .iter_mut()
            .filter(|told| !told.id.is_some_and(is_heard))
        {
            told.id = match told.is_withheld(held) {
                true => None,
                false => told.id.or_else(|| Some(self.next_news())),
            };
        }
        let news = |told: &Told| {
            let id = told.id.filter(|id| !is_heard(*id))?;
            let what = told.what.clone();
            Some(News { id, what })
        };
        let mut later: Vec<News> = told.iter().filter_map(news).collect();
        later.sort_by_key(|news| news.id);
        self.told = told;
        later
    }

    /// Lets go what is older than [`KEPT`] and `is_done`: a task that is not open yet stays with what was added to it
    /// until it is, or until it is cancelled, and a question until the team ends it. Of what has files the words
    /// alone go: nothing else names the files, and the message that brought them to the team tells where they lie.
    pub fn expire(
        &mut self,
        opened: &[Opened],
        now: At,
        is_done: impl Fn(ChatTaskId) -> bool,
    ) {
        let old = |at: At| Timestamp::from(at) + KEPT < Timestamp::from(now);
        let waiting: Vec<ChatMessage> = self
            .given
            .iter()
            .filter(|given| self.waits(given, opened))
            .map(|given| given.thread.clone())
            .collect();
        self.given.retain_mut(|given| {
            let is_told_again =
                matches!(given.answer, Handover::Taken | Handover::Added { .. })
                    && waiting.contains(&given.thread);
            if !old(given.at) || !is_done(given.id) || is_told_again {
                return true;
            }
            given.words = None;
            given.context.let_words_go();
            !given.files.is_empty()
        });
        self.asked.retain_mut(|question| {
            if !old(question.at) || question.waits() {
                return true;
            }
            if let Some(said) = &mut question.said {
                said.let_words_go();
            }
            !question.files().is_empty()
        });
        // A wish outlives its task, so that no entry without it reads as a task that waits.
        let given = &self.given;
        self.cancelled.retain(|cancel| {
            !old(cancel.at)
                || !is_done(cancel.id)
                || given.iter().any(|given| given.message == cancel.task)
        });
    }
}

/// The file. The daemon alone writes it.
#[derive(Debug)]
pub struct HandedFile {
    path: PathBuf,
    turn: Mutex<()>,
}

/// Why the file is not read or not written.
#[derive(Debug, thiserror::Error)]
pub enum HandedError {
    /// The disk refused.
    #[error("{}: {source}", .path.display())]
    Disk {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// It is no such document.
    #[error("{} does not read: {source}", .path.display())]
    Unread {
        /// The file.
        path: PathBuf,
        /// Why.
        source: serde_json::Error,
    },
    /// Another version of co wrote it.
    #[error("{} is version {found}; this co reads {VERSION}", .path.display())]
    Version {
        /// The file.
        path: PathBuf,
        /// Its version.
        found: u32,
    },
}

impl Refuses for HandedError {}

impl HandedFile {
    /// The file in the daemon's `folder`.
    pub fn of(folder: &Path) -> HandedFile {
        HandedFile {
            path: folder.join(FILE),
            turn: Mutex::default(),
        }
    }

    /// What it holds; nothing before the first message.
    pub fn read(&self) -> Result<Handed, HandedError> {
        /// The version is read before anything else, since another one may hold other fields.
        #[derive(Deserialize)]
        struct Versioned {
            v: u32,
        }
        let unread = |source| HandedError::Unread {
            path: self.path.clone(),
            source,
        };
        let text = match fs::read(&self.path) {
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(Handed::default())
            }
            read => read.map_err(|source| self.disk(source))?,
        };
        match serde_json::from_slice(&text).map_err(unread)? {
            Versioned { v: VERSION } => serde_json::from_slice(&text).map_err(unread),
            Versioned { v: found } => Err(HandedError::Version {
                path: self.path.clone(),
                found,
            }),
        }
    }

    /// Makes `change`, which is on the disk before this returns.
    pub fn change<T>(
        &self,
        change: impl FnOnce(&mut Handed) -> T,
    ) -> Result<T, HandedError> {
        let turn = self.turn.lock().whole();
        let before = self.read()?;
        let mut handed = before.clone();
        let changed = change(&mut handed);
        if handed != before {
            let text =
                serde_json::to_vec(&handed).map_err(|source| self.disk(source.into()))?;
            self.path
                .replace_synced(&text)
                .map_err(|source| self.disk(source))?;
        }
        drop(turn);
        Ok(changed)
    }

    fn disk(&self, source: io::Error) -> HandedError {
        HandedError::Disk {
            path: self.path.clone(),
            source,
        }
    }
}
