//! What was said before a message, as it goes to the team with it: every word is somebody's quote, whoever wrote it.

use std::mem;

use co_core::{
    Approvals,
    ChatMessage,
    ChatPerson,
    ChatTaskId,
    SlackTime,
    attached::FileName,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    settings::SlackStanding,
    words::ChatWords,
};

/// What was said before a message. Whatever is empty is not written, so a text without it reads as one that has none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatContext {
    /// Where it was looked for.
    #[serde(default, skip_serializing_if = "Seen::is_unsaid")]
    pub seen: Seen,
    /// What was said, the oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before: Vec<SaidBefore>,
    /// Each message that stood there, whoever wrote it. Once one of them is forgotten, `before` is too: what the
    /// application said there may repeat it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<ChatMessage>,
    /// How many of the oldest messages are left out, since all together are too long.
    #[serde(default, skip_serializing_if = "ChatContext::is_none")]
    pub cut: usize,
    /// The message of the same thread that went to the team before, where this holds only what was said after that one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<ChatTaskId>,
}

/// Where the application looked for what was said before a message.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seen {
    /// It did not say.
    #[default]
    Unsaid,
    /// In the message's thread.
    Thread,
    /// In the place where it began a thread of its own: what stands there may be on something else.
    Place,
    /// Nowhere: Slack does not show it.
    Unread,
    /// One of the messages there was forgotten, and all of it with that one.
    Forgotten,
}

impl Seen {
    fn is_unsaid(&self) -> bool {
        *self == Seen::Unsaid
    }
}

/// Something said before a message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaidBefore {
    /// Who said it.
    pub by: Before,
    /// The words; none where they hold a credential.
    pub words: Option<ChatWords>,
    /// When it was posted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<SlackTime>,
    /// The names of the files beside it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileName>,
}

/// Who said something before a message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Before {
    /// Whoever wrote the message.
    Asker,
    /// The application.
    Application,
    /// Somebody else.
    Person {
        /// Who.
        person: ChatPerson,
        /// How Slack lists them.
        standing: SlackStanding,
    },
    /// Another program.
    Program,
    /// Somebody whose words are attached to the message told before it: a page's preview or a message passed on.
    Attached,
    /// Somebody whose words are attached so to the message itself.
    AttachedHere,
}

impl SaidBefore {
    /// What one takes of [`ChatContext::MOST`] beside its words: its author, its time and its place in the list.
    const FRAME: usize = 200;

    fn characters(&self) -> usize {
        let words = self.words.as_ref().map_or(0, ChatWords::characters);
        let files = self
            .files
            .iter()
            .map(|name| name.to_string().chars().count());
        SaidBefore::FRAME + words + files.sum::<usize>()
    }

    /// Lets go of its words, or of a file's name, where one holds a credential.
    fn clean(&mut self, approvals: &Approvals) {
        self.words.take_if(|words| words.hold_secret(approvals));
        for name in &mut self.files {
            if approvals.split_secret(&name.to_string()).is_some() {
                *name = FileName::from(String::new());
            }
        }
    }
}

impl ChatContext {
    /// The most characters that are kept of one: a long talk, and little beside all that the team's record holds.
    pub const MOST: usize = 60_000;

    fn is_none(cut: &usize) -> bool {
        *cut == 0
    }

    /// The latest of it that is no longer than [`ChatContext::MOST`].
    pub fn fitting(mut self) -> ChatContext {
        let mut left = ChatContext::MOST;
        let fits = self.before.iter().rev().map_while(|said| {
            left = left.checked_sub(said.characters())?;
            Some(())
        });
        let older = self.before.len() - fits.count();
        self.before.drain(..older);
        self.cut = self.cut.saturating_add(older);
        self
    }

    /// It as the team keeps it: no credential that `approvals` know, and no more than fits.
    pub fn kept(mut self, approvals: &Approvals) -> ChatContext {
        for said in &mut self.before {
            said.clean(approvals);
        }
        self.fitting()
    }

    /// What of it was said after `message`, which went to the team as `id`.
    pub fn since(mut self, message: &ChatMessage, id: ChatTaskId) -> ChatContext {
        let ChatMessage::Slack { time: last, .. } = message;
        let all = self.before.len();
        self.before
            .retain(|said| said.time.is_none_or(|time| time > *last));
        // What was cut is older than all that is left.
        if self.before.len() < all {
            self.cut = 0;
        }
        self.since = Some(id);
        self
    }

    /// Lets go of all of it where it holds `message`; whether it did.
    pub fn forget(&mut self, message: &ChatMessage) -> bool {
        let rests = self.after.contains(message);
        if rests {
            *self = ChatContext {
                seen: Seen::Forgotten,
                ..ChatContext::default()
            };
        }
        rests
    }

    /// Lets go of its words. The messages it rests on stay named.
    pub fn let_words_go(&mut self) {
        let after = mem::take(&mut self.after);
        *self = ChatContext {
            after,
            ..ChatContext::default()
        };
    }
}
