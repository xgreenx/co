//! The team behind its one door, as the application sees it: words go in as a task, and news of that task comes back.

use crate::{
    place::SlackPlace,
    settings::{
        SlackGrant,
        SlackRight,
        SlackSettings,
        SlackStanding,
    },
    words::ChatWords,
};
use std::{
    fmt,
    sync::Arc,
};

use co_core::{
    ChatMessage,
    ChatPerson,
    PullRequestRef,
    TaskId,
};
use co_reader::{
    GivenFile,
    Shelf,
};
use serde::{
    Deserialize,
    Serialize,
};

/// Somebody who wants something of the team, with what decides whether they may.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatAsker {
    /// Who.
    pub person: ChatPerson,
    /// Where they wrote.
    pub place: SlackPlace,
    /// How Slack lists them.
    pub standing: SlackStanding,
}

impl ChatAsker {
    /// What they may do where they wrote; none where they may not ask there.
    pub fn grant(&self, settings: &SlackSettings) -> Option<SlackGrant> {
        let ChatPerson::Slack { person } = &self.person;
        match settings.grant(person, self.standing, &self.place) {
            SlackRight::May(grant) => Some(grant),
            SlackRight::Nothing | SlackRight::InChannel => None,
        }
    }

    /// Whether they may give tasks where they wrote.
    pub fn gives_tasks(&self, settings: &SlackSettings) -> bool {
        self.grant(settings).is_some_and(|grant| grant.tasks)
    }
}

/// Somebody's words for the team.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatTask {
    /// The message, which names the task: handed in twice, it is one.
    pub message: ChatMessage,
    /// The first message of its thread.
    pub thread: ChatMessage,
    /// Who wrote it.
    pub by: ChatAsker,
    /// The words.
    pub words: ChatWords,
    /// The files beside them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<GivenFile>,
}

/// Somebody's question that no source answers for sure, for whoever answers in the team's place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TeamQuestion {
    /// The message, which names the question: asked twice, it is one.
    pub message: ChatMessage,
    /// The first message of its thread.
    pub thread: ChatMessage,
    /// Who asks.
    pub by: ChatAsker,
    /// The question.
    pub words: ChatWords,
    /// What the asker and the application said before it in its thread, the oldest first. Nobody else's words are there.
    pub before: Vec<SaidBefore>,
    /// Each message that stood before it in its thread, whoever wrote it. Once one of them is forgotten, `before` is too:
    /// what the application said there may repeat it.
    pub after: Vec<ChatMessage>,
    /// The asker's files: those beside the question, and those of the thread before it, which go with `before`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<GivenFile>,
}

/// Something said before a question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaidBefore {
    /// Who said it.
    pub by: Before,
    /// The words.
    pub words: ChatWords,
}

/// Who said something before a question.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Before {
    /// Whoever asks.
    Asker,
    /// The application.
    Application,
}

/// What the team did with a question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Asked {
    /// Somebody answers it, and the answer comes as news.
    Taken,
    /// Whoever wrote it may not ask there.
    NoRight,
    /// It holds a credential, so none of it is kept.
    Credential,
    /// It is too long.
    TooLong {
        /// The most characters of one.
        most: usize,
    },
    /// The team takes no more questions within this hour.
    TooMany,
}

/// What the team did with somebody's words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Handover {
    /// They are a task now.
    Taken,
    /// They went to the task of their thread.
    Added {
        /// That task; none while it is not open yet.
        id: Option<TaskId>,
    },
    /// The task of their thread is over, and no other starts there.
    Over,
    /// Whoever wrote them may give no task there.
    NoRight,
    /// They hold a credential, so none of them is kept.
    Credential,
    /// They are too long for a task.
    TooLong {
        /// The most characters of one.
        most: usize,
    },
    /// No more tasks are taken today.
    TooMany,
}

/// What became of the wish to cancel a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cancelled {
    /// The task is cancelled.
    Cancelled,
    /// Whoever asks neither gave it nor may give one there.
    NotTheirs,
    /// It was over before.
    Ended,
    /// The team knows no such task.
    Unknown,
}

/// The number of a piece of news. Later news has a greater one, over every restart of the team.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NewsId(pub u64);

impl fmt::Display for NewsId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "news-{}", self.0)
    }
}

/// Something the team wants of the application.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct News {
    /// Its number.
    pub id: NewsId,
    /// What it is.
    pub what: NewsKind,
}

/// What a piece of news is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum NewsKind {
    /// Something became of a task: it is said.
    Task(TaskNews),
    /// A question has its answer, or gets none.
    Question(QuestionNews),
    /// A message is to be forgotten: its answer goes out of the chat, and its record is deleted.
    Forget {
        /// The message.
        message: ChatMessage,
    },
}

/// What became of a question from a chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionNews {
    /// The message that asked.
    pub question: ChatMessage,
    /// The first message of its thread.
    pub thread: ChatMessage,
    /// Who asked.
    pub from: ChatPerson,
    /// What became of it.
    pub kind: QuestionNewsKind,
}

/// What became of a question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum QuestionNewsKind {
    /// It has an answer.
    Answered {
        /// The answer, which the application checks once more.
        words: String,
        /// The pull requests that show it.
        requests: Vec<PullRequestRef>,
    },
    /// The team can't answer it.
    Declined,
}

/// Something that became of a task from a chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskNews {
    /// The first message of the thread the task was given in.
    pub thread: ChatMessage,
    /// Who gave it.
    pub from: ChatPerson,
    /// What became of it.
    pub kind: TaskNewsKind,
}

/// What became of a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum TaskNewsKind {
    /// Work on it can start.
    Opened {
        /// The task.
        id: TaskId,
    },
    /// A pull request for it is open.
    RequestOpened {
        /// The pull request.
        request: PullRequestRef,
    },
    /// A pull request of it is merged.
    RequestMerged {
        /// The pull request.
        request: PullRequestRef,
    },
    /// It is done.
    Done,
    /// It is closed and not done.
    Dropped,
    /// Somebody of the team says something.
    Says {
        /// Their words, which no check has read yet.
        words: String,
    },
}

impl TaskNewsKind {
    /// Whether the thread of a task kept back hears it only once the task is released. That the task is open or over it
    /// hears all the same.
    pub fn waits_for_release(&self) -> bool {
        match self {
            TaskNewsKind::RequestOpened { .. }
            | TaskNewsKind::RequestMerged { .. }
            | TaskNewsKind::Says { .. } => true,
            TaskNewsKind::Opened { .. } | TaskNewsKind::Done | TaskNewsKind::Dropped => {
                false
            }
        }
    }
}

/// Why the team did not answer. Whatever was asked is asked again.
#[derive(Debug, thiserror::Error)]
#[error("the team does not answer: {0}")]
pub struct TeamShut(pub String);

/// The team, behind its one door.
pub trait Team: Send + Sync {
    /// The settings as they are now.
    fn settings(&self) -> Result<Arc<SlackSettings>, TeamShut>;
    /// What answers are drawn from now.
    fn shelf(&self) -> Result<Arc<Shelf>, TeamShut>;
    /// What an answer keeps to now, in the team's words.
    fn rules(&self) -> Result<Arc<str>, TeamShut>;
    /// Hands somebody's words in.
    fn hand(&self, task: &ChatTask) -> Result<Handover, TeamShut>;
    /// Asks the team what no source answers.
    fn ask(&self, question: &TeamQuestion) -> Result<Asked, TeamShut>;
    /// Cancels the task that `task` gave, as `by` wants.
    fn cancel(&self, task: &ChatMessage, by: &ChatAsker) -> Result<Cancelled, TeamShut>;
    /// The news after `after`, all that is kept without one, the oldest first. It returns once there is any.
    fn news(&self, after: Option<NewsId>) -> Result<Vec<News>, TeamShut>;
}
