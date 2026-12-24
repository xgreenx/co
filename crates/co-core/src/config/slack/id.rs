//! Slack's ids, as the settings and the stored record write them: `T0EXAMPLE/U0EXAMPLE1`. An id says who or where;
//! a name in Slack can be anybody's.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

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

impl SlackPerson {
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
