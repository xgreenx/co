//! Where a message stands, as the settings name it.

use std::{
    fmt,
    str::FromStr,
};

use co_core::{
    SlackConversation,
    SlackIdError,
    SlackWorkspace,
};
use serde::{
    Deserialize,
    Serialize,
};

/// A channel, or a message to several people at once.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SlackChannel(SlackConversation);

/// Where a message stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlackPlace {
    /// A channel, or a message to several people at once.
    Channel(SlackChannel),
    /// A message to the application alone.
    Direct,
}

impl SlackChannel {
    /// Its workspace.
    pub fn workspace(&self) -> &SlackWorkspace {
        self.0.workspace()
    }
}

impl From<SlackConversation> for SlackPlace {
    fn from(conversation: SlackConversation) -> SlackPlace {
        match conversation.id().starts_with('D') {
            true => SlackPlace::Direct,
            false => SlackPlace::Channel(SlackChannel(conversation)),
        }
    }
}

impl FromStr for SlackChannel {
    type Err = SlackIdError;

    fn from_str(text: &str) -> Result<SlackChannel, SlackIdError> {
        match text.parse::<SlackConversation>().map(SlackPlace::from) {
            Ok(SlackPlace::Channel(channel)) => Ok(channel),
            Ok(SlackPlace::Direct) | Err(_) => Err(SlackIdError::of(
                text,
                "channel of Slack, such as T0EXAMPLE/C0EXAMPLE",
            )),
        }
    }
}

impl fmt::Display for SlackChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

co_core::as_text!(SlackChannel);
