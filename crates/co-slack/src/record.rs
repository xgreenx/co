//! The record of what became of each message, a line a step.

use std::str::FromStr;

use co_core::{
    At,
    ChatMessage,
    ChatPerson,
};
use serde::{
    Deserialize,
    Serialize,
};

/// The version of [`ChatRecord`]'s line that this co writes and reads.
const VERSION: u32 = 1;

/// One step of what became of a message, a line of the chat's own file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatRecord {
    v: u32,
    /// When it was done.
    pub at: At,
    /// The message.
    pub message: ChatMessage,
    /// The step.
    pub step: ChatStep,
}

/// What became of a message, in the order it goes. A step that was begun and has none after it is done again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ChatStep {
    /// It was heard.
    Taken {
        /// Who wrote it.
        from: ChatPerson,
        /// The message its thread began with; itself where it stands in none.
        thread: ChatMessage,
        /// What it says to the company.
        words: String,
        /// Whether a picture or a file came with it, which nobody reads.
        files: bool,
    },
    /// A model reads it. It counts against what its writer, and everybody in a day, may ask.
    Asked,
    /// Its words go to the team; whether they arrived is not known yet.
    Handed,
    /// It goes to the team as a question; whether it arrived is not known yet.
    Passed,
    /// The team has it as a task.
    Tasked,
    /// This is about to be posted in answer.
    Says {
        /// The text.
        words: String,
    },
    /// Nothing is left to do.
    Done {
        /// The answer's own message; none where nothing was said.
        answer: Option<ChatMessage>,
    },
    /// The team's answer to it was posted, after the application's own.
    Brought {
        /// The answer's own message.
        answer: ChatMessage,
    },
    /// Somebody had it forgotten, maybe before it was heard. It stands alone, so that the message is not heard anew from its chat.
    Forgotten,
}

impl ChatStep {
    /// Whether nothing comes after it.
    pub fn is_last(&self) -> bool {
        matches!(
            self,
            ChatStep::Done { .. } | ChatStep::Brought { .. } | ChatStep::Forgotten
        )
    }
}

/// A line that is no record.
#[derive(Debug, thiserror::Error)]
pub enum ChatRecordError {
    /// It doesn't read.
    #[error("a record of the chat does not read: {0}")]
    Unread(#[from] serde_json::Error),
    /// Another version of co wrote it.
    #[error("a record of the chat is version {0}; this co reads {VERSION}")]
    Version(u32),
}

impl ChatRecord {
    /// `step` of `message`, done at `at`.
    pub fn new(at: At, message: ChatMessage, step: ChatStep) -> ChatRecord {
        ChatRecord {
            v: VERSION,
            at,
            message,
            step,
        }
    }
}

impl FromStr for ChatRecord {
    type Err = ChatRecordError;

    /// The version is read before anything else, since another one may hold other fields.
    fn from_str(line: &str) -> Result<ChatRecord, ChatRecordError> {
        #[derive(Deserialize)]
        struct Versioned {
            v: u32,
        }
        match serde_json::from_str(line)? {
            Versioned { v: VERSION } => Ok(serde_json::from_str(line)?),
            Versioned { v } => Err(ChatRecordError::Version(v)),
        }
    }
}
