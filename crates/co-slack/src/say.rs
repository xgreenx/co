//! What the application says: checked texts alone, and only where nobody else reads along.

use co_core::{
    ChatMessage,
    SlackConversation,
    SlackIdError,
    SlackPerson,
    SlackTime,
    SlackWorkspace,
};
use co_reader::{
    Leaving,
    Proof,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    call::{
        Slack,
        SlackCallError,
    },
    event::Mark,
    settings::SlackStanding,
};

/// What stands under each answer a model wrote.
const NOTICE: &str = "Written by an AI. Please check it before you rely on it.";
/// What a place with somebody from outside reads.
const OUTSIDE: &str = "I answer only in the company's own channels.";
/// The most characters of one block of text, as Slack takes it.
const BLOCK: usize = 3_000;
/// The most links beside a text: a block of Slack's holds ten parts.
const LINKS: usize = 10;

/// A text on its way out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Utterance {
    /// One that a model wrote. It says so.
    Answer(Leaving),
    /// The program's own line.
    Line(Leaving),
}

impl Utterance {
    pub(crate) fn leaving(&self) -> &Leaving {
        match self {
            Utterance::Answer(leaving) | Utterance::Line(leaving) => leaving,
        }
    }
}

/// Where a post stands, and what names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spot {
    /// The channel or the direct message.
    pub conversation: SlackConversation,
    /// The first message of its thread.
    pub thread: SlackTime,
    /// What names this post in its thread: [`Slack::posted`] finds it by that after a crash.
    pub mark: String,
}

/// Why something was not said.
#[derive(Debug, thiserror::Error)]
pub enum Unsaid {
    /// Somebody from outside the company would read it, or somebody who can't be read.
    #[error("somebody outside the company would read it")]
    Overheard,
    /// Slack did not take it.
    #[error(transparent)]
    Call(#[from] SlackCallError),
}

#[derive(Serialize)]
struct Post<'a> {
    channel: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    thread_ts: Option<SlackTime>,
    /// What a notification shows.
    text: String,
    blocks: Vec<Block>,
    unfurl_links: bool,
    unfurl_media: bool,
    metadata: Mark,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    Section { text: Text },
    Context { elements: Vec<Text> },
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Text {
    PlainText { text: String, emoji: bool },
    Mrkdwn { text: String, verbatim: bool },
}

impl Text {
    fn plain(text: String) -> Text {
        Text::PlainText { text, emoji: false }
    }

    /// `proof` as a link with a short name, or a page's name.
    fn proof(proof: &Proof) -> Text {
        let name = match proof {
            Proof::File { path, line, .. } => format!("{path}:{line}"),
            Proof::Request(request) => format!("{}#{}", request.repo, request.number),
            Proof::Page(name) => return Text::plain(Text::escaped(name)),
        };
        let name: String = name.chars().filter(|c| !c.is_control()).collect();
        Text::Mrkdwn {
            text: format!("<{proof}|{}>", Text::escaped(&name)),
            verbatim: true,
        }
    }

    /// `text` with the three characters that Slack reads as marks written as it asks for them.
    fn escaped(text: &str) -> String {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }
}

impl<'a> Post<'a> {
    fn of(
        channel: &'a str,
        thread: Option<SlackTime>,
        mark: &str,
        utterance: &Utterance,
    ) -> Post<'a> {
        let leaving = utterance.leaving();
        let mut parts = vec![String::new()];
        for c in leaving.text().chars() {
            let c = Text::escaped(c.encode_utf8(&mut [0; 4]));
            match parts.last_mut() {
                Some(part) if part.chars().count() + c.len() <= BLOCK => {
                    part.push_str(&c)
                }
                _ => parts.push(c),
            }
        }
        let sections = parts.into_iter().map(|part| Block::Section {
            text: Text::plain(part),
        });
        let links: Vec<Text> = leaving
            .proofs()
            .iter()
            .take(LINKS)
            .map(Text::proof)
            .collect();
        let notice = matches!(utterance, Utterance::Answer(_))
            .then(|| vec![Text::plain(NOTICE.to_owned())]);
        let below = [Some(links), notice].into_iter().flatten();
        let below = below.filter(|elements| !elements.is_empty());
        Post {
            channel,
            thread_ts: thread,
            text: Text::escaped(leaving.text()),
            blocks: sections
                .chain(below.map(|elements| Block::Context { elements }))
                .collect(),
            unfurl_links: false,
            unfurl_media: false,
            metadata: Mark::of(mark),
        }
    }
}

impl Slack {
    /// Says `utterance` at `spot`, where only the company reads along at this moment.
    pub fn say(&self, spot: &Spot, utterance: &Utterance) -> Result<ChatMessage, Unsaid> {
        match self.room(&spot.conversation)?.is_closed() {
            true => Ok(self.post_at(spot, utterance)?),
            false => Err(Unsaid::Overheard),
        }
    }

    /// Says at `spot`, whoever reads along, that the application answers in the company's own channels alone.
    pub fn turn_away(&self, spot: &Spot) -> Result<ChatMessage, SlackCallError> {
        self.post_at(spot, &Utterance::Line(Leaving::from(OUTSIDE)))
    }

    /// Says `utterance` to `person` alone, while they are a full member. `mark` names it.
    pub fn tell(
        &self,
        person: &SlackPerson,
        mark: &str,
        utterance: &Utterance,
    ) -> Result<ChatMessage, Unsaid> {
        match self.standing(person)? {
            SlackStanding::Member => Ok(self.post(
                person.workspace(),
                &Post::of(person.user(), None, mark, utterance),
            )?),
            SlackStanding::Outside => Err(Unsaid::Overheard),
        }
    }

    /// Takes the application's own post `time` in `conversation` back. One that is gone already counts as taken back.
    pub fn unsay(
        &self,
        conversation: &SlackConversation,
        time: SlackTime,
    ) -> Result<(), SlackCallError> {
        #[derive(Serialize)]
        struct Gone<'a> {
            channel: &'a str,
            ts: SlackTime,
        }
        #[derive(Deserialize)]
        struct Deleted {}
        let channel = conversation.id();
        match self.write::<Deleted>("chat.delete", &Gone { channel, ts: time }) {
            Ok(Deleted {}) => Ok(()),
            Err(SlackCallError::Refused { error, .. })
                if error == "message_not_found" =>
            {
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    fn post_at(
        &self,
        spot: &Spot,
        utterance: &Utterance,
    ) -> Result<ChatMessage, SlackCallError> {
        let conversation = &spot.conversation;
        let post = Post::of(conversation.id(), Some(spot.thread), &spot.mark, utterance);
        self.post(conversation.workspace(), &post)
    }

    fn post(
        &self,
        workspace: &SlackWorkspace,
        post: &Post<'_>,
    ) -> Result<ChatMessage, SlackCallError> {
        #[derive(Deserialize)]
        struct Posted {
            channel: String,
            ts: SlackTime,
        }
        let method = "chat.postMessage";
        let posted: Posted = self.write(method, post)?;
        let conversation: Result<SlackConversation, SlackIdError> =
            format!("{workspace}/{}", posted.channel).parse();
        Ok(ChatMessage::Slack {
            conversation: conversation
                .map_err(|source| SlackCallError::Id { method, source })?,
            time: posted.ts,
        })
    }
}
