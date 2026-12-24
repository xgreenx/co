//! What comes to the company from a chat with people outside its tool.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::at::At;
use crate::config::{Approvals, SlackConversation, SlackPerson, SlackTime};
use crate::line::WrittenOut;
use crate::text::EveryLine as _;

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

/// A message, by what names it in its chat. The same event heard twice names the same message.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "chat", rename_all = "snake_case", deny_unknown_fields)]
pub enum ChatMessage {
    /// One in Slack.
    Slack {
        /// Where it stands.
        conversation: SlackConversation,
        /// When it was written.
        time: SlackTime,
    },
}

/// Somebody who writes, by the id their chat gives them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "chat", rename_all = "snake_case", deny_unknown_fields)]
pub enum ChatPerson {
    /// Somebody in Slack.
    Slack {
        /// Their id.
        person: SlackPerson,
    },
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
    /// Somebody had it forgotten. It stands alone, so that the message is not heard anew from its chat.
    Forgotten,
}

impl ChatStep {
    /// Whether nothing comes after it.
    pub fn is_last(&self) -> bool {
        matches!(self, ChatStep::Done { .. } | ChatStep::Forgotten)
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

/// The words of a task as somebody wrote them in a chat. They read only as a quote: nothing hands them out bare, so
/// no decision, answer or lifted hold can be made of them.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ChatWords(String);

impl From<String> for ChatWords {
    fn from(words: String) -> ChatWords {
        ChatWords(words)
    }
}

impl ChatWords {
    /// How many characters they have.
    pub fn characters(&self) -> usize {
        self.0.chars().count()
    }

    /// Whether `approvals` finds a credential in them.
    pub fn hold_secret(&self, approvals: &Approvals) -> bool {
        approvals.split_secret(&self.0).is_some()
    }
}

impl fmt::Display for ChatWords {
    /// Each line behind `> `, with every mark that hides or turns text written out.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, line) in self.0.every_line().into_iter().enumerate() {
            if at > 0 {
                f.write_str("\n")?;
            }
            write!(f, "> {}", WrittenOut(line))?;
        }
        Ok(())
    }
}

impl fmt::Debug for ChatWords {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ChatWords({} characters)", self.characters())
    }
}
