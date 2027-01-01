//! A message of the owner's from the manager's chat: kept once, whole, and named by each decision that stands on it.

use std::{
    fmt,
    ops::Range,
    str::FromStr,
};

use co_core::{
    Approvals,
    At,
    TaskId,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use super::point::found;

/// What stands where a credential stood.
const CREDENTIAL: &str = "[a credential is left out]";
/// What stands where the words on a task stood whose texts stay with its members.
const KEPT: &str = "[left out: it stays with its task's members]";

/// The id of a message: the uuid of its entry in the conversation, which a link names too.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct EntryId(String);

/// A text that is no id of a message.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0:?} is no id of a message: 0f8fad5b-d9cb-469f-a165-70867728950e")]
pub struct EntryIdError(String);

impl FromStr for EntryId {
    type Err = EntryIdError;

    fn from_str(text: &str) -> Result<EntryId, EntryIdError> {
        let groups: Vec<&str> = text.split('-').collect();
        let hex = |group: &&str| group.bytes().all(|byte| byte.is_ascii_hexdigit());
        let lengths = groups.iter().map(|group| group.len());
        if lengths.eq([8, 4, 4, 4, 12]) && groups.iter().all(hex) {
            return Ok(EntryId(text.to_owned()));
        }
        Err(EntryIdError(text.to_owned()))
    }
}

co_core::as_text!(EntryId);

impl fmt::Display for EntryId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A message that the owner typed in the manager's chat. It stays readable once the conversation is gone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// Its id.
    pub id: EntryId,
    /// The conversation, by the uuid that names its transcript.
    pub session: String,
    /// When it was sent.
    pub at: At,
    /// Its text, each line as written. What the app marks as pasted stands between its marks.
    pub text: String,
    /// The words in it on tasks whose texts stay with their members.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<Kept>,
}

/// Words of a message on a task whose texts stay with its members.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// The task.
    pub task: TaskId,
    /// The words, as they stand in the message.
    pub words: String,
}

/// Words that a message does not hold.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("the message does not hold {0:?}: copy the words as they stand there")]
pub struct NotHeld(String);

impl Message {
    /// It with a mark in the place of each credential.
    pub fn without_credentials(mut self, approvals: &Approvals) -> Message {
        // From the last one back, so that the places before stay right.
        for Range { start, end } in approvals.secrets_in(&self.text).into_iter().rev() {
            self.text.replace_range(start..end, CREDENTIAL);
        }
        self
    }

    /// It with `words` as what it says on `task`. Refused where it does not hold them.
    pub fn keeping(
        mut self,
        task: &TaskId,
        words: &[String],
    ) -> Result<Message, NotHeld> {
        for words in words {
            let found = found(&self.text, words).ok_or_else(|| NotHeld(words.clone()))?;
            self.kept.push(Kept {
                task: task.clone(),
                words: self.text[found].to_owned(),
            });
        }
        Ok(self)
    }

    /// Its text for whoever reads it beside a decision of `task`: a mark stands where it speaks of another task whose texts
    /// stay with its members.
    pub fn text_in(&self, task: Option<&str>) -> String {
        let hidden = self
            .kept
            .iter()
            .filter(|kept| Some(kept.task.as_str()) != task);
        // All are found in the text as it was said: a mark put in for one part may break up another that holds it.
        let mut places: Vec<Range<usize>> = hidden
            .flat_map(|kept| self.text.match_indices(&kept.words))
            .map(|(at, words)| at..at + words.len())
            .collect();
        places.sort_by_key(|place| place.start);
        places.dedup_by(|next, place| {
            let touches = next.start <= place.end;
            if touches {
                place.end = place.end.max(next.end);
            }
            touches
        });
        let mut text = self.text.clone();
        for place in places.into_iter().rev() {
            text.replace_range(place, KEPT);
        }
        text
    }
}

/// How sure it is that the owner typed the words of a decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proof {
    /// `co` took them from the message itself.
    Typed,
    /// They stand in the log of the owner's page.
    Page,
    /// Exactly one message of their day holds them.
    Found,
    /// No message is known that holds them.
    Unknown,
}

impl fmt::Display for Proof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Proof::Typed => "typed by the owner",
            Proof::Page => "typed by the owner on the page",
            Proof::Found => "found by day and words",
            Proof::Unknown => "not proven",
        })
    }
}
