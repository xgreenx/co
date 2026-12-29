//! What stands in a channel or a thread already: the talk before a question, what was said while nobody listened, and
//! the application's own answers.

use co_core::{
    ChatMessage,
    SlackConversation,
    SlackPerson,
    SlackTime,
};
use serde::Deserialize;

use crate::{
    call::{
        Slack,
        SlackCallError,
        SlackSelf,
    },
    event::{
        Event,
        Heard,
        Mark,
        written,
    },
    room::{
        PAGE,
        Page,
        Paging,
    },
    say::Spot,
};

/// Who said something in a thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Speaker {
    /// The application itself.
    Own,
    /// Somebody, or a program that posts as a user of its own.
    Other(SlackPerson),
    /// A program without a user.
    Program,
}

/// Something said in a thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remark {
    /// When it was posted, which names it in its conversation.
    pub time: SlackTime,
    /// Who said it.
    pub by: Speaker,
    /// What it says.
    pub words: String,
}

/// A page of messages.
#[derive(Deserialize)]
struct Messages {
    messages: Vec<Event>,
    #[serde(default)]
    response_metadata: Paging,
}

impl Page for Messages {
    type Item = Event;

    fn parts(self) -> (Vec<Event>, Paging) {
        (self.messages, self.response_metadata)
    }
}

impl Slack {
    /// The talk in the thread of `heard` before it, the oldest first.
    pub fn before(
        &self,
        heard: &Heard,
        own: &SlackSelf,
    ) -> Result<Vec<Remark>, SlackCallError> {
        let messages = self.replies(&heard.conversation, heard.thread, None)?;
        let before = messages.into_iter().filter_map(|event| {
            let time = event.ts.filter(|time| *time < heard.time)?;
            Some((time, event))
        });
        let workspace = heard.conversation.workspace();
        let remarks = before.map(|(time, event)| {
            let by = event
                .user
                .as_deref()
                .map(|user| SlackPerson::of(workspace, user));
            let by = match by {
                Some(Ok(person)) if person == own.user => Speaker::Own,
                Some(Ok(person)) => Speaker::Other(person),
                Some(Err(_)) | None => Speaker::Program,
            };
            let words = written(&event.text.unwrap_or_default());
            Remark { time, by, words }
        });
        Ok(remarks.collect())
    }

    /// The application's own post at `spot`.
    pub fn posted(
        &self,
        spot: &Spot,
        own: &SlackSelf,
    ) -> Result<Option<ChatMessage>, SlackCallError> {
        let mark = Mark::of(&spot.mark);
        let messages = self.replies(&spot.conversation, spot.thread, None)?;
        let own = messages.iter().find(|event| event.is_marked(own, &mark));
        Ok(own
            .and_then(|event| event.ts)
            .map(|time| ChatMessage::Slack {
                conversation: spot.conversation.clone(),
                time,
            }))
    }

    /// What was said to the application in `conversation` after `last`, outside its threads, the oldest first.
    pub fn missed(
        &self,
        conversation: &SlackConversation,
        last: SlackTime,
        own: &SlackSelf,
    ) -> Result<Vec<Heard>, SlackCallError> {
        let last = last.to_string();
        let asked = [
            ("channel", conversation.id()),
            ("oldest", &last),
            ("limit", PAGE),
        ];
        let mut messages = self.messages("conversations.history", &asked)?;
        // Slack lists a channel the newest first.
        messages.reverse();
        Ok(Slack::heard(messages, conversation, own))
    }

    /// What was said to the application after `last` in the thread of `conversation` that began at `thread`.
    pub fn missed_in(
        &self,
        (conversation, thread): (&SlackConversation, SlackTime),
        last: SlackTime,
        own: &SlackSelf,
    ) -> Result<Vec<Heard>, SlackCallError> {
        let mut messages = self.replies(conversation, thread, Some(last))?;
        // The thread's first message comes with every reading of it.
        messages.retain(|event| event.ts > Some(last));
        Ok(Slack::heard(messages, conversation, own))
    }

    fn heard(
        messages: Vec<Event>,
        conversation: &SlackConversation,
        own: &SlackSelf,
    ) -> Vec<Heard> {
        let to_us = messages
            .into_iter()
            .filter(|event| event.is_to(own, conversation));
        to_us
            .filter_map(|event| event.heard(conversation, own).ok())
            .collect()
    }

    fn replies(
        &self,
        conversation: &SlackConversation,
        thread: SlackTime,
        after: Option<SlackTime>,
    ) -> Result<Vec<Event>, SlackCallError> {
        let (thread, after) = (thread.to_string(), after.map(|after| after.to_string()));
        let mut asked = vec![
            ("channel", conversation.id()),
            ("ts", &thread),
            ("limit", PAGE),
            ("include_all_metadata", "true"),
        ];
        asked.extend(after.as_deref().map(|after| ("oldest", after)));
        self.messages("conversations.replies", &asked)
    }

    fn messages(
        &self,
        method: &'static str,
        asked: &[(&str, &str)],
    ) -> Result<Vec<Event>, SlackCallError> {
        self.all::<Messages>(method, asked)?
            .ok_or(SlackCallError::Endless { method })
    }
}
