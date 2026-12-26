//! What names a message and its writer in a chat with people outside the company's tool.

use serde::{
    Deserialize,
    Serialize,
};

mod slack;

pub use slack::{
    SlackConversation,
    SlackIdError,
    SlackPerson,
    SlackTime,
    SlackWorkspace,
};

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
