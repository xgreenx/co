//! What Slack pushes, read as somebody's message to the application.

use co_core::{
    ChatMessage,
    ChatPerson,
    SlackConversation,
    SlackIdError,
    SlackPerson,
    SlackTime,
    SlackWorkspace,
};
use serde::{
    Deserialize,
    Serialize,
    de::IgnoredAny,
};

use crate::{
    book::Noted,
    call::SlackSelf,
    files::Listed,
    link::SlackLink,
    place::SlackPlace,
    record::{
        ChatRecord,
        ChatStep,
    },
    say::Spot,
};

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
    /// Whether Slack pushed it with a file. Slack promises no word of one there: [`Slack::talk`](crate::Slack::talk) lists them.
    pub files: bool,
}

impl Heard {
    /// The message whose record is `steps`; none where it was forgotten.
    pub(crate) fn again(steps: &[ChatRecord]) -> Option<Heard> {
        let first = steps.first()?;
        let ChatStep::Taken {
            from: ChatPerson::Slack { person },
            thread: ChatMessage::Slack { time: thread, .. },
            words,
            files,
        } = &first.step
        else {
            return None;
        };
        let ChatMessage::Slack { conversation, time } = &first.message;
        Some(Heard {
            conversation: conversation.clone(),
            time: *time,
            thread: *thread,
            from: person.clone(),
            words: words.clone(),
            files: *files,
        })
    }

    /// Its name in the record.
    pub fn message(&self) -> ChatMessage {
        self.at(self.time)
    }

    /// Where its answer stands.
    pub(crate) fn spot(&self) -> Spot {
        Spot {
            conversation: self.conversation.clone(),
            thread: self.thread,
            mark: self.time.to_string(),
        }
    }

    /// The name of the message its thread began with.
    pub fn thread(&self) -> ChatMessage {
        self.at(self.thread)
    }

    /// The message that was posted at `time` in its conversation.
    pub(crate) fn at(&self, time: SlackTime) -> ChatMessage {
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

/// A message, as Slack pushes it and as its lists hold it.
#[derive(Deserialize)]
pub(crate) struct Event {
    #[serde(rename = "type")]
    kind: String,
    subtype: Option<String>,
    channel_type: Option<String>,
    channel: Option<String>,
    pub(crate) user: Option<String>,
    pub(crate) text: Option<String>,
    pub(crate) ts: Option<SlackTime>,
    thread_ts: Option<SlackTime>,
    edited: Option<IgnoredAny>,
    bot_id: Option<IgnoredAny>,
    bot_profile: Option<IgnoredAny>,
    app_id: Option<IgnoredAny>,
    #[serde(default)]
    pub(crate) files: Vec<Known<Listed>>,
    #[serde(default)]
    attachments: Vec<Known<Attachment>>,
    #[serde(default)]
    blocks: Vec<Known<Block>>,
    /// What the program that posted it put beside it.
    metadata: Option<Beside>,
}

/// A part of a message that Slack documents loosely: one of another form counts for nothing.
#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum Known<T> {
    Read(T),
    Other(IgnoredAny),
}

impl<T> Known<T> {
    fn read(&self) -> Option<&T> {
        match self {
            Known::Read(part) => Some(part),
            Known::Other(IgnoredAny) => None,
        }
    }

    pub(crate) fn into_read(self) -> Option<T> {
        match self {
            Known::Read(part) => Some(part),
            Known::Other(IgnoredAny) => None,
        }
    }
}

/// What a program has beside its text. On a person's message it is what somebody else wrote: the preview of a page that the
/// message links, or a message that it passes on.
#[derive(Deserialize)]
struct Attachment {
    author_name: Option<String>,
    from_url: Option<String>,
    pretext: Option<String>,
    title: Option<String>,
    title_link: Option<String>,
    text: Option<String>,
    #[serde(default)]
    fields: Vec<Known<Field>>,
    #[serde(default)]
    blocks: Vec<Known<Block>>,
    /// The same in plain words.
    fallback: Option<String>,
}

/// A line of an attachment's table.
#[derive(Deserialize)]
struct Field {
    #[serde(default)]
    title: String,
    #[serde(default)]
    value: String,
}

/// What is attached to a person's message.
pub(crate) struct Attached {
    /// Its words, behind a line that says whose they are.
    pub(crate) words: String,
    /// The message that it was passed on from; none for a page.
    pub(crate) of: Option<SlackLink>,
}

impl Attachment {
    /// Its lines behind one that says whose they are, as far as Slack does; none where it has none.
    fn passed_on(&self) -> Option<Attached> {
        let is_there = |origin: &&String| !origin.trim().is_empty();
        let origins = [&self.author_name, &self.from_url];
        let origin = origins.into_iter().flatten().find(is_there);
        let origin = origin.map(|origin| format!("From {origin}:"));
        let lines = self.lines().into_iter().map(str::to_owned);
        let lines: Vec<String> = origin.into_iter().chain(lines).collect();
        let link = self.from_url.as_deref();
        (!lines.is_empty()).then(|| Attached {
            words: written(&lines.join("\n")),
            of: link.and_then(|link| link.parse().ok()),
        })
    }

    fn lines(&self) -> Vec<&str> {
        let parts = [&self.pretext, &self.title, &self.title_link, &self.text];
        let fields = self.fields.iter().filter_map(Known::read);
        let blocks = self.blocks.iter().filter_map(Known::read);
        let is_there = |line: &&str| !line.trim().is_empty();
        let lines: Vec<&str> = parts
            .into_iter()
            .filter_map(Option::as_deref)
            .chain(fields.flat_map(|field| [field.title.as_str(), &field.value]))
            .chain(blocks.flat_map(Block::lines))
            .filter(is_there)
            .collect();
        match lines.is_empty() {
            true => {
                let fallback = self.fallback.as_deref().filter(is_there);
                fallback.into_iter().collect()
            }
            false => lines,
        }
    }
}

/// A block of a program's post, of which its texts are read.
#[derive(Deserialize)]
struct Block {
    text: Option<Known<BlockText>>,
    #[serde(default)]
    fields: Vec<Known<BlockText>>,
    #[serde(default)]
    elements: Vec<Known<BlockText>>,
}

#[derive(Deserialize)]
struct BlockText {
    text: String,
}

impl Block {
    fn lines(&self) -> impl Iterator<Item = &str> {
        let all = self.text.iter().chain(&self.fields).chain(&self.elements);
        all.filter_map(Known::read).map(|part| part.text.as_str())
    }
}

/// What stands unseen beside a post.
#[derive(Deserialize)]
#[serde(untagged)]
enum Beside {
    Mark(Mark),
    /// Another program's.
    Other(IgnoredAny),
}

/// What a post of the application carries unseen, so that it finds its own answer again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Mark {
    event_type: String,
    event_payload: Marked,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Marked {
    mark: String,
}

impl Mark {
    /// The one of `mark`.
    pub(crate) fn of(mark: &str) -> Mark {
        Mark {
            event_type: "company_answer".to_owned(),
            event_payload: Marked {
                mark: mark.to_owned(),
            },
        }
    }
}

impl Heard {
    /// The message in the event `text`, to the application that is `own`.
    pub(crate) fn of(text: &str, own: &SlackSelf) -> Result<Heard, Ignored> {
        let Payload { team_id, event } = serde_json::from_str(text)?;
        let Some(channel) = &event.channel else {
            return Err(Ignored::Other);
        };
        let conversation: SlackConversation = format!("{team_id}/{channel}").parse()?;
        let direct = event.channel_type.as_deref() == Some("im");
        match (event.kind.as_str(), SlackPlace::from(conversation.clone())) {
            ("app_mention", SlackPlace::Channel(_)) => {}
            ("message", SlackPlace::Direct) if direct => {}
            _ => return Err(Ignored::Other),
        }
        // Its first form was pushed before. A list holds a message once, in its newest form.
        if event.edited.is_some() {
            return Err(Ignored::Edit);
        }
        event.heard(&conversation, own)
    }
}

impl Event {
    /// Whether it is a message to the application that is `own`, in `conversation`.
    pub(crate) fn is_to(
        &self,
        own: &SlackSelf,
        conversation: &SlackConversation,
    ) -> bool {
        let mentions = |text: &String| text.contains(&own.mention());
        SlackPlace::from(conversation.clone()) == SlackPlace::Direct
            || self.text.as_ref().is_some_and(mentions)
    }

    /// Whether a program posted it, which may do so in the name of a person.
    pub(crate) fn is_programs(&self) -> bool {
        self.bot_id.is_some() || self.bot_profile.is_some() || self.app_id.is_some()
    }

    /// The text; none where it is empty.
    fn said(&self) -> Option<&str> {
        self.text.as_deref().filter(|text| !text.trim().is_empty())
    }

    fn block_lines(&self) -> impl Iterator<Item = &str> {
        let blocks = self.blocks.iter().filter_map(Known::read);
        blocks.flat_map(Block::lines)
    }

    /// What whoever posted it says: its text, or its blocks' where it has none.
    pub(crate) fn words(&self) -> String {
        match self.said() {
            Some(text) => written(text),
            None => written(&self.block_lines().collect::<Vec<_>>().join("\n")),
        }
    }

    /// All that a program says in it: its text, what its blocks say beside that, and what it attached. A program writes its text
    /// for notifications, which show no block.
    pub(crate) fn program_words(&self) -> String {
        let said = self.said();
        let is_new = |line: &&str| !said.is_some_and(|said| said.contains(line.trim()));
        let attached = self.attachments.iter().filter_map(Known::read);
        let lines = said.into_iter().chain(self.block_lines().filter(is_new));
        let lines: Vec<&str> =
            lines.chain(attached.flat_map(Attachment::lines)).collect();
        written(&lines.join("\n"))
    }

    /// Each thing that is attached to a person's message, which somebody else wrote.
    pub(crate) fn attached(&self) -> impl Iterator<Item = Attached> {
        let attached = self.attachments.iter().filter_map(Known::read);
        attached.filter_map(Attachment::passed_on)
    }

    /// Whether the application that is `own` posted it with `mark`.
    pub(crate) fn is_marked(&self, own: &SlackSelf, mark: &Mark) -> bool {
        self.user.as_deref() == Some(own.user.user())
            && matches!(&self.metadata, Some(Beside::Mark(beside)) if beside == mark)
    }

    /// What a person says in it, in `conversation`.
    pub(crate) fn heard(
        self,
        conversation: &SlackConversation,
        own: &SlackSelf,
    ) -> Result<Heard, Ignored> {
        if self.is_programs() {
            return Err(Ignored::Program);
        }
        match self.subtype.as_deref() {
            None | Some("file_share" | "thread_broadcast") => {}
            Some("bot_message") => return Err(Ignored::Program),
            Some("message_changed") => return Err(Ignored::Edit),
            Some(_) => return Err(Ignored::Other),
        }
        let (Some(user), Some(time)) = (self.user, self.ts) else {
            return Err(Ignored::Other);
        };
        let from = SlackPerson::of(conversation.workspace(), &user)?;
        if from == own.user {
            return Err(Ignored::Program);
        }
        Ok(Heard {
            conversation: conversation.clone(),
            time,
            thread: self.thread_ts.unwrap_or(time),
            from,
            words: written(&self.text.unwrap_or_default().replace(&own.mention(), "")),
            files: !self.files.is_empty(),
        })
    }
}

/// `text` as its writer typed it: Slack writes three characters as entities.
pub(crate) fn written(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .trim()
        .to_owned()
}
