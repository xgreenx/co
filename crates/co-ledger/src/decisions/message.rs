//! A message of the owner's from the manager's chat: kept once, whole, and named by each decision that stands on it; and the
//! question that it answers.

use std::{
    fmt,
    ops::Range,
    str::FromStr,
};

use co_core::{
    Approvals,
    At,
    OneLine as _,
    TaskId,
    company::OWNER,
    pasted,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use super::{
    Reader,
    point::found,
};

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

impl fmt::Display for EntryId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

co_core::as_text!(EntryId);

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

/// What the owner was asked, where the words alone say too little: a yes, a number. It is the words of whoever asked, so no
/// check of a yes reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerAsked {
    /// The number of the item on the owner's list that asked it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<u32>,
    /// The task that it was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskId>,
    /// Its text.
    pub text: String,
    /// The words in it on tasks whose texts stay with their members.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<Kept>,
}

/// Words of a text on a task whose texts stay with its members.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// The task.
    pub task: TaskId,
    /// The words, as they stand in the text.
    pub words: String,
}

impl Kept {
    /// The words as they stand in `text`; none where it does not hold them.
    pub fn of(task: &TaskId, words: &str, text: &str) -> Option<Kept> {
        let found = found(text, words)?;
        Some(Kept {
            task: task.clone(),
            words: text[found].to_owned(),
        })
    }

    /// `text` with a mark in the place of each part of `kept`.
    pub(crate) fn hide<'k>(text: &str, kept: impl Iterator<Item = &'k Kept>) -> String {
        Kept::hide_in((text, 0..text.len()), kept)
    }

    /// The same for what stands at `of` in `text`, where a part of `kept` may begin before it or end behind it.
    fn hide_in<'k>(
        (text, of): (&str, Range<usize>),
        kept: impl Iterator<Item = &'k Kept>,
    ) -> String {
        // All are found in the text as it was said: a mark put in for one part may break up another that holds it.
        let places = kept
            .flat_map(|kept| text.match_indices(&kept.words))
            .map(|(at, words)| at.max(of.start)..(at + words.len()).min(of.end))
            .filter(|place| !place.is_empty());
        let mut hidden = text[of.clone()].to_owned();
        for place in joined(places.collect()).into_iter().rev() {
            hidden.replace_range(place.start - of.start..place.end - of.start, KEPT);
        }
        hidden
    }
}

/// `places` in their order, those that touch as one.
pub(crate) fn joined(mut places: Vec<Range<usize>>) -> Vec<Range<usize>> {
    places.sort_by_key(|place| place.start);
    places.dedup_by(|next, place| {
        let touches = next.start <= place.end;
        if touches {
            place.end = place.end.max(next.end);
        }
        touches
    });
    places
}

/// Cuts what may stand in no log.
pub trait Cuts {
    /// `text` with a mark in the place of each credential.
    fn cut(&self, text: &str) -> String;
}

impl Cuts for Approvals {
    fn cut(&self, text: &str) -> String {
        let mut cut = text.to_owned();
        // From the last one back, so that the places before stay right.
        for place in self.secrets_in(text).into_iter().rev() {
            cut.replace_range(place, CREDENTIAL);
        }
        cut
    }
}

impl Message {
    /// Its text without what the owner pasted into it, which is not their own.
    pub fn own(&self) -> String {
        pasted::without(&self.text)
    }

    /// `words`, which are words of it, with a mark in the place of what `reader` may not have.
    pub fn words_for(&self, words: &str, reader: &Reader<'_>) -> String {
        self.without(words, &reader.hidden(&self.kept).collect::<Vec<_>>())
    }

    /// The same for `words` as a line of an intake quotes them, which may hold a mark already.
    pub fn line_for(&self, words: &str, reader: &Reader<'_>) -> String {
        let shown = self.words_for(words, reader).one_line();
        let hidden = reader.hidden(&self.kept).map(|kept| Kept {
            task: kept.task.clone(),
            words: kept.words.one_line(),
        });
        Kept::hide(&shown, hidden.collect::<Vec<_>>().iter())
    }

    /// The same for each of `hidden`.
    pub(crate) fn without(&self, words: &str, hidden: &[&Kept]) -> String {
        if hidden.is_empty() {
            return words.to_owned();
        }
        let hidden = hidden.iter().copied();
        let place = found(&pasted::blanked(&self.text), words);
        let place = place.filter(|place| {
            pasted::without(&self.text[place.clone()]).one_line() == words.one_line()
        });
        match place {
            Some(place) => {
                let shown = Kept::hide_in((&self.text, place), hidden);
                pasted::without(&shown)
            }
            None => Kept::hide(words, hidden),
        }
    }

    /// Whether `other`, the same message read anew, says what this one does, once `approvals` cut both.
    pub fn says(&self, other: &str, approvals: &Approvals) -> bool {
        approvals.cut(&self.text) == approvals.cut(other)
    }
}

/// How sure it is that the owner typed the words of a decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proof {
    /// `co` read them in the message itself, at this moment.
    Typed(At),
    /// They stand in the log of the owner's page.
    Page,
    /// Somebody copied them, and `co` found the one message of that time that holds them.
    Found {
        /// How many characters of the message the copy lacks; none where the log keeps the message.
        longer: Option<usize>,
    },
    /// Somebody copied them, and no message is known that holds them.
    Unknown,
}

impl fmt::Display for Proof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Proof::Typed(read) => {
                write!(f, "typed in the manager's chat, read at {read}")
            }
            Proof::Page => f.write_str("typed on the owner's page"),
            Proof::Found { longer } => {
                f.write_str("found by day and words")?;
                match longer {
                    None => Ok(()),
                    Some(0) => f.write_str(" in a message that says no more"),
                    Some(more) => write!(f, ", and {OWNER} typed {more} characters more"),
                }
            }
            Proof::Unknown => f.write_str("not proven"),
        }
    }
}
