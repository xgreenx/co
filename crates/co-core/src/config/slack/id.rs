//! Slack's ids, as the settings and the stored record write them: `T0EXAMPLE/U0EXAMPLE1`. An id says who or where;
//! a name in Slack can be anybody's.

use std::fmt;
use std::str::FromStr;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::SlackPlace;
use crate::ChatMessage;

/// A text that is no id of Slack's.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{text:?} is no {what}")]
pub struct SlackIdError {
    text: String,
    what: &'static str,
}

/// Whether `text` is an id that starts with one of `kinds`: capital letters and digits.
fn is_id(text: &str, kinds: &[char]) -> bool {
    text.len() > 1 && text.starts_with(kinds) && text.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// A workspace.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SlackWorkspace(String);

/// A person, in the workspace they belong to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SlackPerson {
    workspace: SlackWorkspace,
    user: String,
}

/// A channel, or a message to several people at once.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SlackChannel {
    workspace: SlackWorkspace,
    channel: String,
}

/// Where messages follow one another: a channel, a message to several people at once, or one to the application alone.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SlackConversation {
    workspace: SlackWorkspace,
    id: String,
}

/// When a message was written, which is its name in its conversation: `1760000000.000100`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SlackTime {
    seconds: u64,
    micros: u32,
}

/// The link that Slack's "Copy link" gives of a message. It names the workspace by its address, not by its id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SlackLink {
    conversation: String,
    time: SlackTime,
}

impl SlackLink {
    /// The message, were it one of `workspace`.
    pub fn in_workspace(&self, workspace: &SlackWorkspace) -> ChatMessage {
        ChatMessage::Slack {
            conversation: SlackConversation {
                workspace: workspace.clone(),
                id: self.conversation.clone(),
            },
            time: self.time,
        }
    }
}

impl FromStr for SlackLink {
    type Err = SlackIdError;

    fn from_str(text: &str) -> Result<SlackLink, SlackIdError> {
        let read = || {
            let (host, path) = text.strip_prefix("https://")?.split_once("/archives/")?;
            let (id, message) = path.split_once("/p")?;
            let digits = message.split_once('?').map_or(message, |(digits, _)| digits);
            let (seconds, micros) = digits.split_at_checked(digits.len().checked_sub(6)?)?;
            let is_slack = host.ends_with(".slack.com") && is_id(id, &['C', 'G', 'D']);
            is_slack.then_some(SlackLink {
                conversation: id.to_owned(),
                time: format!("{seconds}.{micros}").parse().ok()?,
            })
        };
        read().ok_or_else(|| SlackIdError {
            text: text.to_owned(),
            what: "link to a message in Slack, such as https://acme.slack.com/archives/C0EXAMPLE/p1760000000000100",
        })
    }
}

impl fmt::Display for SlackLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let SlackTime { seconds, micros } = self.time;
        write!(
            f,
            "https://app.slack.com/archives/{}/p{seconds}{micros:06}",
            self.conversation
        )
    }
}

impl TryFrom<String> for SlackLink {
    type Error = SlackIdError;

    fn try_from(text: String) -> Result<SlackLink, SlackIdError> {
        text.parse()
    }
}

impl From<SlackLink> for String {
    fn from(link: SlackLink) -> String {
        link.to_string()
    }
}

impl SlackConversation {
    /// Its workspace.
    pub fn workspace(&self) -> &SlackWorkspace {
        &self.workspace
    }

    /// Its id in Slack's calls.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// What kind of place it is.
    pub fn place(&self) -> SlackPlace {
        match self.id.starts_with('D') {
            true => SlackPlace::Direct,
            false => SlackPlace::Channel(SlackChannel {
                workspace: self.workspace.clone(),
                channel: self.id.clone(),
            }),
        }
    }
}

impl From<SlackTime> for Timestamp {
    /// The moment, or the last one there is for a time past every calendar.
    fn from(time: SlackTime) -> Timestamp {
        let seconds = i64::try_from(time.seconds).unwrap_or(i64::MAX);
        let nanos = i32::try_from(time.micros).unwrap_or(0).saturating_mul(1_000);
        Timestamp::new(seconds, nanos).unwrap_or(Timestamp::MAX)
    }
}

impl SlackPerson {
    /// The user `user` of `workspace`.
    pub fn of(workspace: &SlackWorkspace, user: &str) -> Result<SlackPerson, SlackIdError> {
        format!("{workspace}/{user}").parse()
    }

    /// Their workspace.
    pub fn workspace(&self) -> &SlackWorkspace {
        &self.workspace
    }

    /// Their id in Slack's calls.
    pub fn user(&self) -> &str {
        &self.user
    }
}

impl SlackChannel {
    /// Its workspace.
    pub fn workspace(&self) -> &SlackWorkspace {
        &self.workspace
    }

    /// Its id in Slack's calls.
    pub fn channel(&self) -> &str {
        &self.channel
    }
}

impl FromStr for SlackWorkspace {
    type Err = SlackIdError;

    fn from_str(text: &str) -> Result<SlackWorkspace, SlackIdError> {
        match is_id(text, &['T', 'E']) {
            true => Ok(SlackWorkspace(text.to_owned())),
            false => Err(SlackIdError {
                text: text.to_owned(),
                what: "workspace of Slack, such as T0EXAMPLE",
            }),
        }
    }
}

impl FromStr for SlackPerson {
    type Err = SlackIdError;

    fn from_str(text: &str) -> Result<SlackPerson, SlackIdError> {
        match text.split_once('/') {
            Some((workspace, user)) if is_id(user, &['U', 'W']) => Ok(SlackPerson {
                workspace: workspace.parse()?,
                user: user.to_owned(),
            }),
            _ => Err(SlackIdError {
                text: text.to_owned(),
                what: "person in Slack, such as T0EXAMPLE/U0EXAMPLE",
            }),
        }
    }
}

impl FromStr for SlackChannel {
    type Err = SlackIdError;

    fn from_str(text: &str) -> Result<SlackChannel, SlackIdError> {
        match text.split_once('/') {
            Some((workspace, channel)) if is_id(channel, &['C', 'G']) => Ok(SlackChannel {
                workspace: workspace.parse()?,
                channel: channel.to_owned(),
            }),
            _ => Err(SlackIdError {
                text: text.to_owned(),
                what: "channel of Slack, such as T0EXAMPLE/C0EXAMPLE",
            }),
        }
    }
}

impl FromStr for SlackConversation {
    type Err = SlackIdError;

    fn from_str(text: &str) -> Result<SlackConversation, SlackIdError> {
        match text.split_once('/') {
            Some((workspace, id)) if is_id(id, &['C', 'G', 'D']) => Ok(SlackConversation {
                workspace: workspace.parse()?,
                id: id.to_owned(),
            }),
            _ => Err(SlackIdError {
                text: text.to_owned(),
                what: "conversation in Slack, such as T0EXAMPLE/C0EXAMPLE",
            }),
        }
    }
}

impl FromStr for SlackTime {
    type Err = SlackIdError;

    fn from_str(text: &str) -> Result<SlackTime, SlackIdError> {
        let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
        let read = text
            .split_once('.')
            .filter(|(seconds, micros)| digits(seconds) && !seconds.starts_with('0') && digits(micros))
            .filter(|(_, micros)| micros.len() == 6)
            .and_then(|(seconds, micros)| Some((seconds.parse().ok()?, micros.parse().ok()?)));
        match read {
            Some((seconds, micros)) => Ok(SlackTime { seconds, micros }),
            None => Err(SlackIdError {
                text: text.to_owned(),
                what: "time of a message in Slack, such as 1760000000.000100",
            }),
        }
    }
}

impl fmt::Display for SlackConversation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.workspace, self.id)
    }
}

impl fmt::Display for SlackTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{:06}", self.seconds, self.micros)
    }
}

impl TryFrom<String> for SlackConversation {
    type Error = SlackIdError;

    fn try_from(text: String) -> Result<SlackConversation, SlackIdError> {
        text.parse()
    }
}

impl TryFrom<String> for SlackTime {
    type Error = SlackIdError;

    fn try_from(text: String) -> Result<SlackTime, SlackIdError> {
        text.parse()
    }
}

impl From<SlackConversation> for String {
    fn from(conversation: SlackConversation) -> String {
        conversation.to_string()
    }
}

impl From<SlackTime> for String {
    fn from(time: SlackTime) -> String {
        time.to_string()
    }
}

impl fmt::Display for SlackWorkspace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for SlackPerson {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.workspace, self.user)
    }
}

impl fmt::Display for SlackChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.workspace, self.channel)
    }
}

impl TryFrom<String> for SlackWorkspace {
    type Error = SlackIdError;

    fn try_from(text: String) -> Result<SlackWorkspace, SlackIdError> {
        text.parse()
    }
}

impl TryFrom<String> for SlackPerson {
    type Error = SlackIdError;

    fn try_from(text: String) -> Result<SlackPerson, SlackIdError> {
        text.parse()
    }
}

impl TryFrom<String> for SlackChannel {
    type Error = SlackIdError;

    fn try_from(text: String) -> Result<SlackChannel, SlackIdError> {
        text.parse()
    }
}

impl From<SlackWorkspace> for String {
    fn from(workspace: SlackWorkspace) -> String {
        workspace.0
    }
}

impl From<SlackPerson> for String {
    fn from(person: SlackPerson) -> String {
        person.to_string()
    }
}

impl From<SlackChannel> for String {
    fn from(channel: SlackChannel) -> String {
        channel.to_string()
    }
}
