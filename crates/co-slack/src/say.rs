//! What the application says: checked texts alone, and only where nobody else reads along.

use std::iter;

use co_core::{
    ChatMessage,
    SlackConversation,
    SlackIdError,
    SlackPerson,
    SlackTime,
    SlackWorkspace,
};
use co_reader::{
    FilesTold,
    GivenFile,
    Layout,
    Leaving,
    Look,
    Piece,
    Proof,
    Run,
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
    place::SlackPlace,
    settings::SlackStanding,
};

/// What stands under each answer a model wrote.
const NOTICE: &str = "Written by an AI. Please check it before you rely on it.";
/// What stands under each post in a channel: Slack brings the application no other message from there, and it asks for what was
/// said before one that names it.
const NAMED: &str =
    "In a channel I read a message that names me, and what was said just before it.";
/// What a place with somebody from outside reads.
const OUTSIDE: &str = "I answer only in the company's own channels.";
/// The most links beside a text: a block of Slack's holds ten parts.
const LINKS: usize = 10;
/// The deepest indent of a list. Slack names no bound; a deeper list stands there too.
const DEEPEST: usize = 4;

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

    /// It, with what is told of `files` below it; the same where there are none.
    pub(crate) fn with(self, files: &[GivenFile]) -> Utterance {
        if files.is_empty() {
            return self;
        }
        match self {
            Utterance::Answer(leaving) => {
                Utterance::Answer(leaving.and(FilesTold(files)))
            }
            Utterance::Line(leaving) => Utterance::Line(leaving.and(FilesTold(files))),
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
    RichText { elements: Vec<Rich> },
    Context { elements: Vec<Text> },
}

/// A piece of a text in Slack's own form. Slack reads no mark in its words, so they mention nobody and open nothing.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Rich {
    RichTextSection {
        elements: Vec<Words>,
    },
    RichTextList {
        style: Bullets,
        indent: usize,
        /// How many numbers a numbered list leaves out.
        offset: u64,
        elements: Vec<Rich>,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Bullets {
    Bullet,
    Ordered,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Words {
    Text {
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        style: Option<Style>,
    },
}

#[derive(Serialize)]
struct Style {
    bold: bool,
    code: bool,
}

impl From<&Run> for Words {
    fn from(run: &Run) -> Words {
        let Look { bold, code } = run.look;
        Words::Text {
            text: run.text.clone(),
            style: (run.look != Look::default()).then_some(Style { bold, code }),
        }
    }
}

impl Rich {
    fn section(runs: &[Run]) -> Rich {
        Rich::RichTextSection {
            elements: runs.iter().map(Words::from).collect(),
        }
    }

    /// The pieces of `layout`, each paragraph but the first below an empty line.
    fn pieces(layout: &Layout) -> Vec<Rich> {
        let pieces = layout.pieces().iter().enumerate();
        pieces
            .map(|(at, piece)| match piece {
                Piece::Paragraph(runs) => {
                    let gap = (at > 0).then(|| Words::Text {
                        text: "\n".to_owned(),
                        style: None,
                    });
                    Rich::RichTextSection {
                        elements: gap
                            .into_iter()
                            .chain(runs.iter().map(Words::from))
                            .collect(),
                    }
                }
                Piece::List {
                    first,
                    depth,
                    points,
                } => Rich::RichTextList {
                    style: match first {
                        Some(_) => Bullets::Ordered,
                        None => Bullets::Bullet,
                    },
                    indent: (*depth).min(DEEPEST),
                    offset: first.map_or(0, |first| first.saturating_sub(1)),
                    elements: points.iter().map(|point| Rich::section(point)).collect(),
                },
            })
            .collect()
    }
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

    /// `proof` as a link with a short name; none for a page of the program, which nobody can open.
    fn proof(proof: &Proof) -> Option<Text> {
        let name = match proof {
            Proof::File { path, line, .. } => format!("{path}:{line}"),
            Proof::Request(request) => format!("{}#{}", request.repo, request.number),
            Proof::Page(_) => return None,
        };
        let name: String = name.chars().filter(|c| !c.is_control()).collect();
        Some(Text::Mrkdwn {
            text: format!("<{proof}|{}>", Text::escaped(&name)),
            verbatim: true,
        })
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
        in_channel: bool,
    ) -> Post<'a> {
        let leaving = utterance.leaving();
        let said = Block::RichText {
            elements: Rich::pieces(leaving.layout()),
        };
        let links: Vec<Text> = leaving
            .proofs()
            .iter()
            .filter_map(Text::proof)
            .take(LINKS)
            .collect();
        let is_answer = matches!(utterance, Utterance::Answer(_));
        let notes = [(is_answer, NOTICE), (in_channel, NAMED)]
            .into_iter()
            .filter(|(is_due, _)| *is_due)
            .map(|(_, note)| Text::plain(note.to_owned()))
            .collect();
        let below = [links, notes].into_iter();
        let below = below.filter(|elements: &Vec<Text>| !elements.is_empty());
        Post {
            channel,
            thread_ts: thread,
            text: Text::escaped(&leaving.text()),
            blocks: iter::once(said)
                .chain(below.map(|elements| Block::Context { elements }))
                .collect(),
            unfurl_links: false,
            unfurl_media: false,
            metadata: Mark::of(mark),
        }
    }

    /// The same with the words of `utterance` in one paragraph, its lists as lines and nothing in bold.
    fn plain(mut self, utterance: &Utterance) -> Post<'a> {
        let words = Run {
            text: utterance.leaving().text(),
            look: Look::default(),
        };
        let said = Block::RichText {
            elements: vec![Rich::section(&[words])],
        };
        self.blocks.splice(..1, [said]);
        self
    }
}

impl Slack {
    /// Says `utterance` at `spot`, where only the company reads along at this moment.
    pub fn say(&self, spot: &Spot, utterance: &Utterance) -> Result<ChatMessage, Unsaid> {
        let room = self.room(&spot.conversation)?;
        let in_channel = matches!(room.place(), SlackPlace::Channel(_));
        match room.is_closed() {
            true => Ok(self.post_at(spot, utterance, in_channel)?),
            false => Err(Unsaid::Overheard),
        }
    }

    /// Says at `spot`, whoever reads along, that the application answers in the company's own channels alone.
    pub fn turn_away(&self, spot: &Spot) -> Result<ChatMessage, SlackCallError> {
        self.post_at(spot, &Utterance::Line(Leaving::from(OUTSIDE)), false)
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
                Post::of(person.user(), None, mark, utterance, false),
                utterance,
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
        in_channel: bool,
    ) -> Result<ChatMessage, SlackCallError> {
        let conversation = &spot.conversation;
        let thread = Some(spot.thread);
        let post = Post::of(conversation.id(), thread, &spot.mark, utterance, in_channel);
        self.post(conversation.workspace(), post, utterance)
    }

    /// Sends `post`, which says `utterance`, and once more in its plain form where Slack refuses the first.
    fn post(
        &self,
        workspace: &SlackWorkspace,
        post: Post<'_>,
        utterance: &Utterance,
    ) -> Result<ChatMessage, SlackCallError> {
        #[derive(Deserialize)]
        struct Posted {
            channel: String,
            ts: SlackTime,
        }
        let method = "chat.postMessage";
        let posted: Posted = match self.write(method, &post) {
            Err(error) if error.is_form() => {
                tracing::warn!(%error, "slack: a post goes out in its plain form");
                let plain = post.plain(utterance);
                let posted = self.write(method, &plain);
                if let Err(error) = &posted
                    && error.is_form()
                {
                    let (channel, thread) = (plain.channel, plain.thread_ts);
                    tracing::error!(%error, %workspace, channel, ?thread, "slack: a post is lost, refused in its plain form too");
                }
                posted?
            }
            posted => posted?,
        };
        let conversation: Result<SlackConversation, SlackIdError> =
            format!("{workspace}/{}", posted.channel).parse();
        Ok(ChatMessage::Slack {
            conversation: conversation
                .map_err(|source| SlackCallError::Id { method, source })?,
            time: posted.ts,
        })
    }
}
