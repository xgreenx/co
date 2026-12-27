//! Slack's ids, as the settings and the stored record write them: `T0EXAMPLE/U0EXAMPLE1`. An id says who or where;
//! a name in Slack can be anybody's.

use std::{
    fmt,
    str::FromStr,
};

use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

/// A text that is no id of Slack's.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{text:?} is no {what}")]
pub struct SlackIdError {
    text: String,
    what: &'static str,
}

impl SlackIdError {
    /// `text` is not what `what` says it should be.
    pub fn of(text: impl Into<String>, what: &'static str) -> SlackIdError {
        SlackIdError {
            text: text.into(),
            what,
        }
    }
}

/// Whether `text` is an id that starts with one of `kinds`: capital letters and digits.
fn is_id(text: &str, kinds: &[char]) -> bool {
    text.len() > 1
        && text.starts_with(kinds)
        && text
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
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

/// Where messages follow one another: a channel, a message to several people at once, or one to the application alone.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SlackConversation {
    workspace: SlackWorkspace,
    id: String,
}

/// When a message was written, which is its name in its conversation: `1760000000.000100`.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct SlackTime {
    seconds: u64,
    micros: u32,
}

impl SlackConversation {
    /// The conversation `id` of `workspace`.
    pub fn of(
        workspace: &SlackWorkspace,
        id: &str,
    ) -> Result<SlackConversation, SlackIdError> {
        format!("{workspace}/{id}").parse()
    }

    /// Its workspace.
    pub fn workspace(&self) -> &SlackWorkspace {
        &self.workspace
    }

    /// Its id in Slack's calls.
    pub fn id(&self) -> &str {
        &self.id
    }
}

impl From<SlackTime> for Timestamp {
    /// The moment, or the last one there is for a time past every calendar.
    fn from(time: SlackTime) -> Timestamp {
        let seconds = i64::try_from(time.seconds).unwrap_or(i64::MAX);
        let nanos = i32::try_from(time.micros)
            .unwrap_or(0)
            .saturating_mul(1_000);
        Timestamp::new(seconds, nanos).unwrap_or(Timestamp::MAX)
    }
}

impl SlackPerson {
    /// The user `user` of `workspace`.
    pub fn of(
        workspace: &SlackWorkspace,
        user: &str,
    ) -> Result<SlackPerson, SlackIdError> {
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

crate::checked_text!(
    SlackWorkspace,
    |text| is_id(text, &['T', 'E']),
    SlackIdError,
    |text| { SlackIdError::of(text, "workspace of Slack, such as T0EXAMPLE") }
);

impl FromStr for SlackPerson {
    type Err = SlackIdError;

    fn from_str(text: &str) -> Result<SlackPerson, SlackIdError> {
        match text.split_once('/') {
            Some((workspace, user)) if is_id(user, &['U', 'W']) => Ok(SlackPerson {
                workspace: workspace.parse()?,
                user: user.to_owned(),
            }),
            _ => Err(SlackIdError::of(
                text,
                "person in Slack, such as T0EXAMPLE/U0EXAMPLE",
            )),
        }
    }
}

impl FromStr for SlackConversation {
    type Err = SlackIdError;

    fn from_str(text: &str) -> Result<SlackConversation, SlackIdError> {
        match text.split_once('/') {
            Some((workspace, id)) if is_id(id, &['C', 'G', 'D']) => {
                Ok(SlackConversation {
                    workspace: workspace.parse()?,
                    id: id.to_owned(),
                })
            }
            _ => Err(SlackIdError::of(
                text,
                "conversation in Slack, such as T0EXAMPLE/C0EXAMPLE",
            )),
        }
    }
}

impl FromStr for SlackTime {
    type Err = SlackIdError;

    fn from_str(text: &str) -> Result<SlackTime, SlackIdError> {
        let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
        let read = text
            .split_once('.')
            .filter(|(seconds, micros)| {
                digits(seconds) && !seconds.starts_with('0') && digits(micros)
            })
            .filter(|(_, micros)| micros.len() == 6)
            .and_then(|(seconds, micros)| {
                Some((seconds.parse().ok()?, micros.parse().ok()?))
            });
        match read {
            Some((seconds, micros)) => Ok(SlackTime { seconds, micros }),
            None => Err(SlackIdError::of(
                text,
                "time of a message in Slack, such as 1760000000.000100",
            )),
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

crate::as_text!(SlackConversation);

crate::as_text!(SlackTime);

impl fmt::Display for SlackPerson {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.workspace, self.user)
    }
}

crate::as_text!(SlackPerson);
