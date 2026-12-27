//! The link that Slack's "Copy link" gives of a message.

use std::{
    fmt,
    str::FromStr,
    sync::LazyLock,
};

use co_core::{
    ChatMessage,
    SlackConversation,
    SlackIdError,
    SlackTime,
    SlackWorkspace,
    pattern,
};
use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
};

/// Its address, the conversation, and the time without its dot.
static LINK: LazyLock<Regex> = pattern!(
    r"^https://[^/]+\.slack\.com/archives/([CGD][A-Z0-9]+)/p([0-9]+)([0-9]{6})(?:\?.*)?$"
);

/// The link that Slack's "Copy link" gives of a message. It names the workspace by its address, not by its id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SlackLink {
    conversation: String,
    time: SlackTime,
}

impl SlackLink {
    /// The message, were it one of `workspace`.
    pub fn in_workspace(
        &self,
        workspace: &SlackWorkspace,
    ) -> Result<ChatMessage, SlackIdError> {
        Ok(ChatMessage::Slack {
            conversation: SlackConversation::of(workspace, &self.conversation)?,
            time: self.time,
        })
    }
}

impl FromStr for SlackLink {
    type Err = SlackIdError;

    fn from_str(text: &str) -> Result<SlackLink, SlackIdError> {
        let read = || {
            let (_, [conversation, seconds, micros]) = LINK.captures(text)?.extract();
            Some(SlackLink {
                conversation: conversation.to_owned(),
                time: format!("{seconds}.{micros}").parse().ok()?,
            })
        };
        read().ok_or_else(|| {
            SlackIdError::of(
                text,
                "link to a message in Slack, such as https://acme.slack.com/archives/C0EXAMPLE/p1760000000000100",
            )
        })
    }
}

impl fmt::Display for SlackLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let time = self.time.to_string().replace('.', "");
        write!(
            f,
            "https://app.slack.com/archives/{}/p{time}",
            self.conversation
        )
    }
}

co_core::as_text!(SlackLink);
