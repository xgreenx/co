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

use crate::context::Threaded;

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
    /// When its thread began, where the link says so.
    thread: Option<SlackTime>,
}

impl SlackLink {
    /// What a link's query calls the thread of a reply.
    const THREAD: &str = "thread_ts=";

    /// The thread that the query of the link `text` names for a message of `time`; none where it can't be that one's.
    fn thread(text: &str, time: SlackTime) -> Option<SlackTime> {
        let (_, query) = text.split_once('?')?;
        let named = query
            .split('&')
            .find_map(|part| part.strip_prefix(SlackLink::THREAD))?;
        named.parse().ok().filter(|thread| *thread <= time)
    }

    /// The message, were it one of `workspace`.
    pub fn in_workspace(
        &self,
        workspace: &SlackWorkspace,
    ) -> Result<Threaded, SlackIdError> {
        Ok(Threaded {
            message: ChatMessage::Slack {
                conversation: SlackConversation::of(workspace, &self.conversation)?,
                time: self.time,
            },
            thread: self.thread,
        })
    }
}

impl FromStr for SlackLink {
    type Err = SlackIdError;

    fn from_str(text: &str) -> Result<SlackLink, SlackIdError> {
        let read = || {
            let (_, [conversation, seconds, micros]) = LINK.captures(text)?.extract();
            let time = format!("{seconds}.{micros}").parse().ok()?;
            Some(SlackLink {
                conversation: conversation.to_owned(),
                time,
                thread: SlackLink::thread(text, time),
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
        )?;
        match self.thread {
            Some(thread) => write!(f, "?{}{thread}", SlackLink::THREAD),
            None => Ok(()),
        }
    }
}

co_core::as_text!(SlackLink);
