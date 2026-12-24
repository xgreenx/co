//! What Slack pushes, read as somebody's message to the application.

use co_core::{ChatMessage, SlackConversation, SlackIdError, SlackPerson, SlackPlace, SlackTime, SlackWorkspace};
use serde::Deserialize;
use serde::de::IgnoredAny;

use crate::book::Noted;
use crate::call::SlackSelf;

/// Somebody's message to the application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    /// Where it stands.
    pub conversation: SlackConversation,
    /// When it was written.
    pub time: SlackTime,
    /// The message its thread began with; itself where it stands in none.
    pub thread: SlackTime,
    /// Who wrote it, as Slack names them in the application's workspace. Whether they belong to it, the
    /// [`Room`](crate::Room) says.
    pub from: SlackPerson,
    /// What it says, without the mention of the application.
    pub words: String,
    /// Whether it came with a file, which nobody reads.
    pub files: bool,
}

impl Heard {
    /// Its name in the record.
    pub fn message(&self) -> ChatMessage {
        self.at(self.time)
    }

    /// The name of the message its thread began with.
    pub fn thread(&self) -> ChatMessage {
        self.at(self.thread)
    }

    fn at(&self, time: SlackTime) -> ChatMessage {
        ChatMessage::Slack {
            conversation: self.conversation.clone(),
            time,
        }
    }
}

/// Why an event is no message to answer. Nothing is said to any of them.
#[derive(Debug, thiserror::Error)]
pub enum Ignored {
    /// A program wrote it. An answer could go round for ever between two of them.
    #[error("a program wrote it")]
    Program,
    /// It is the new form of a message, which changes nothing.
    #[error("it is an edit")]
    Edit,
    /// It is something else that happens in Slack.
    #[error("it is no message to the application")]
    Other,
    /// It does not read.
    #[error("it does not read: {0}")]
    Unread(#[from] serde_json::Error),
    /// It names somebody or something by no id of Slack's.
    #[error(transparent)]
    Id(#[from] SlackIdError),
}

impl Ignored {
    /// That nothing has to be written down of it.
    pub fn noted(&self) -> Noted {
        Noted::NOTHING
    }
}

/// An event, with what it came in.
#[derive(Deserialize)]
struct Payload {
    team_id: SlackWorkspace,
    event: Event,
}

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    subtype: Option<String>,
    channel_type: Option<String>,
    channel: Option<String>,
    user: Option<String>,
    text: Option<String>,
    ts: Option<SlackTime>,
    thread_ts: Option<SlackTime>,
    edited: Option<IgnoredAny>,
    bot_id: Option<IgnoredAny>,
    bot_profile: Option<IgnoredAny>,
    app_id: Option<IgnoredAny>,
    #[serde(default)]
    files: Vec<IgnoredAny>,
}

impl Heard {
    /// The message in the event `text`, to the application that is `own`.
    pub(crate) fn of(text: &str, own: &SlackSelf) -> Result<Heard, Ignored> {
        let Payload { team_id, event } = serde_json::from_str(text)?;
        if event.bot_id.is_some() || event.bot_profile.is_some() || event.app_id.is_some() {
            return Err(Ignored::Program);
        }
        if event.edited.is_some() {
            return Err(Ignored::Edit);
        }
        match event.subtype.as_deref() {
            None | Some("file_share" | "thread_broadcast") => {}
            Some("bot_message") => return Err(Ignored::Program),
            Some("message_changed") => return Err(Ignored::Edit),
            Some(_) => return Err(Ignored::Other),
        }
        let (Some(channel), Some(user), Some(time)) = (event.channel, event.user, event.ts) else {
            return Err(Ignored::Other);
        };
        let conversation: SlackConversation = format!("{team_id}/{channel}").parse()?;
        let direct = event.channel_type.as_deref() == Some("im");
        match (event.kind.as_str(), conversation.place()) {
            ("app_mention", SlackPlace::Channel(_)) => {}
            ("message", SlackPlace::Direct) if direct => {}
            _ => return Err(Ignored::Other),
        }
        let from = SlackPerson::of(&team_id, &user)?;
        if from == own.user {
            return Err(Ignored::Program);
        }
        let mention = format!("<@{}>", own.user.user());
        Ok(Heard {
            conversation,
            time,
            thread: event.thread_ts.unwrap_or(time),
            from,
            words: written(&event.text.unwrap_or_default().replace(&mention, "")),
            files: !event.files.is_empty(),
        })
    }
}

/// `text` as its writer typed it: Slack writes three characters as entities.
fn written(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .trim()
        .to_owned()
}
