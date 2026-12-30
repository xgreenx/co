//! Claude Code's transcripts: a session's turns and the message ties its own `co msg` calls make, and a subagent's
//! totals.

use std::{
    borrow::Cow,
    collections::BTreeSet,
    ops::Not,
};

use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use serde_json::value::RawValue;

use crate::{
    json::{
        Raw,
        object,
    },
    mail::MessageNumber,
    prices::Prices,
    refs::{
        COMMAND,
        Carried,
        MESSAGE_ID,
        NOTICE,
        READ,
        REMINDER,
        REVIEW,
        SEND,
        SENT,
        Sorted,
        head,
        refs,
    },
    tokens::ClaudeUsage,
    turn::{
        ClosedTurn,
        Turn,
    },
};

/// How much of a subagent's first prompt names its tasks.
const FIRST: usize = 4000;
/// How much of a subagent's first prompt says whether it reviews.
const FIRST_REVIEW: usize = 400;

/// One record of a transcript, by the fields the readers take.
#[derive(Deserialize)]
struct Record<'a> {
    #[serde(default, rename = "type", borrow)]
    kind: Option<Cow<'a, str>>,
    #[serde(default, borrow)]
    timestamp: Option<Cow<'a, str>>,
    #[serde(default, rename = "isSidechain")]
    sidechain: Option<bool>,
    #[serde(default, rename = "isCompactSummary")]
    compact: Option<bool>,
    #[serde(default, rename = "isMeta")]
    meta: Option<bool>,
    #[serde(default, rename = "sessionId", borrow)]
    session: Option<Cow<'a, str>>,
    #[serde(default, rename = "requestId", borrow)]
    request: Option<Cow<'a, str>>,
    #[serde(default, borrow)]
    message: Option<Message<'a>>,
    #[serde(default, borrow)]
    attachment: Option<&'a RawValue>,
}

/// What a record that is no message attaches, by the fields the readers take.
#[derive(Deserialize)]
struct Attachment<'a> {
    #[serde(default, rename = "type", borrow)]
    kind: Option<Cow<'a, str>>,
    #[serde(default, borrow)]
    content: Option<&'a RawValue>,
}

impl Attachment<'_> {
    /// The text a hook added to what the session reads; none for another kind.
    fn added(&self) -> Option<String> {
        let content = self
            .content
            .filter(|_| self.kind.as_deref() == Some("hook_additional_context"))?;
        let texts: Vec<String> = serde_json::from_str(content.get()).ok()?;
        Some(texts.join("\n"))
    }
}

#[derive(Deserialize)]
struct Message<'a> {
    #[serde(default, borrow)]
    content: Option<&'a RawValue>,
    #[serde(default)]
    usage: Option<ClaudeUsage>,
    #[serde(default, borrow)]
    model: Option<Cow<'a, str>>,
    #[serde(default, borrow)]
    id: Option<Cow<'a, str>>,
}

/// A content block, by the fields the readers take; its text and a tool's input and result are read when needed.
#[derive(Deserialize)]
struct Block<'a> {
    #[serde(default, rename = "type", borrow)]
    kind: Option<Cow<'a, str>>,
    #[serde(default, borrow)]
    text: Option<&'a RawValue>,
    #[serde(default, borrow)]
    name: Option<Cow<'a, str>>,
    #[serde(default, borrow)]
    id: Option<Cow<'a, str>>,
    #[serde(default, borrow)]
    input: Option<&'a RawValue>,
    #[serde(default, borrow)]
    tool_use_id: Option<Cow<'a, str>>,
    #[serde(default, borrow)]
    content: Option<&'a RawValue>,
}

/// A message's content: its text, or its blocks.
enum Content<'a> {
    Text(String),
    Blocks(Vec<Block<'a>>),
}

impl<'a> Content<'a> {
    /// The content `raw` holds; a missing one reads as no text, one of no known shape as no blocks.
    fn of(raw: Option<&'a RawValue>) -> Content<'a> {
        let Some(raw) = raw else {
            return Content::Text(String::new());
        };
        match raw.get().as_bytes().first() {
            Some(b'"') => {
                Content::Text(serde_json::from_str(raw.get()).unwrap_or_default())
            }
            // Each block on its own: one of a shape no reader knows leaves the others.
            Some(b'[') => Content::Blocks(
                serde_json::from_str::<Vec<&'a RawValue>>(raw.get())
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|block| serde_json::from_str(block.get()).ok())
                    .collect(),
            ),
            _ => Content::Blocks(Vec::new()),
        }
    }

    fn blocks(&self) -> &[Block<'a>] {
        match self {
            Content::Text(_) => &[],
            Content::Blocks(blocks) => blocks,
        }
    }

    /// Its text: the text, or its text blocks' joined by a space.
    fn text(&self) -> String {
        match self {
            Content::Text(text) => text.clone(),
            Content::Blocks(blocks) => blocks
                .iter()
                .filter(|block| block.is("text"))
                .map(|block| block.text.and_then(Raw::text).unwrap_or_default())
                .collect::<Vec<_>>()
                .join(" "),
        }
    }

    fn holds_tool_result(&self) -> bool {
        self.blocks().iter().any(|block| block.is("tool_result"))
    }
}

impl Block<'_> {
    fn is(&self, kind: &str) -> bool {
        self.kind.as_deref() == Some(kind)
    }

    fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }
}

impl Record<'_> {
    fn content(&self) -> Content<'_> {
        Content::of(self.message.as_ref().and_then(|message| message.content))
    }

    /// The text it brought the session, beside what a tool printed: a prompt, a hook's feedback or a text a hook added.
    /// A summary of the turns before it brings nothing new.
    fn brought(&self, content: &Content<'_>) -> String {
        if self.is("user") && self.compact != Some(true) {
            return content.text();
        }
        self.attachment
            .and_then(|raw| object::<Attachment<'_>>(raw.get().as_bytes()))
            .and_then(|attached| attached.added())
            .unwrap_or_default()
    }

    /// When it was written; none when its time is missing or no time.
    fn at(&self) -> Option<Timestamp> {
        self.timestamp.as_deref().and_then(|at| at.parse().ok())
    }

    fn is(&self, kind: &str) -> bool {
        self.kind.as_deref() == Some(kind)
    }

    /// Adds an assistant record to `turn`: its request's tokens under the request's id, and its tool calls.
    fn add_to(&self, turn: &mut Turn, content: &Content<'_>, prices: &Prices) {
        let Some(message) = &self.message else {
            return;
        };
        if let Some(usage) = &message.usage {
            let tokens =
                usage.tokens(prices, message.model.as_deref().unwrap_or_default());
            match self.request.as_deref().or(message.id.as_deref()) {
                Some(id) => turn.request(id.to_owned(), tokens),
                None => turn.bill(tokens),
            }
        }
        for block in content.blocks().iter().filter(|block| block.is("tool_use")) {
            turn.call(
                block.name.as_deref().unwrap_or_default(),
                block.id(),
                block.input,
            );
        }
    }
}

/// What reading a session transcript keeps between reads: its last turn, which later records extend, and its `co msg
/// send` calls whose output has not come.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionRead {
    /// The last turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<Turn>,
    /// The sends awaiting their output.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub sending: BTreeSet<String>,
    /// The session that wrote the last line which names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

/// What a read of a session transcript added: the turns a later prompt closed, the messages its sends reported and
/// those it read.
#[derive(Debug, Default)]
pub struct SessionGrowth {
    /// Turns no later record changes.
    pub closed: Vec<ClosedTurn>,
    /// Messages its own `co msg send` reported sending.
    pub sent: Vec<MessageNumber>,
    /// Messages its `co msg read` marked read, and those carried to it whole, which count as read.
    pub read: Vec<MessageNumber>,
}

impl SessionRead {
    /// Adds one line of the transcript: a prompt starts a turn, the rest extend the last; a line that is no record
    /// counts nothing.
    pub fn take(&mut self, line: &[u8], prices: &Prices, grown: &mut SessionGrowth) {
        let Some(record) = object::<Record<'_>>(line) else {
            return;
        };
        if let Some(session) = &record.session
            && self.session.as_deref() != Some(session)
        {
            self.session = Some(session.clone().into_owned());
        }
        let content = record.content();
        self.tie(&content, grown);
        if record.sidechain == Some(true) {
            return;
        }
        self.extend(&record, &content, prices, grown);
        // A prompt starts its turn before the messages it carries are that turn's.
        let brought = record.brought(&content);
        for message in Carried::all(&brought) {
            grown.read.extend(message.id.parse::<MessageNumber>());
            if let Some(turn) = self.open.as_mut() {
                turn.carried(message.text);
            }
        }
    }

    /// Starts a turn with a prompt, or extends the last with another record.
    fn extend(
        &mut self,
        record: &Record<'_>,
        content: &Content<'_>,
        prices: &Prices,
        grown: &mut SessionGrowth,
    ) {
        let at = record.at();
        if record.is("user") {
            let text = content.text();
            let prompt = !(content.holds_tool_result()
                || record.compact == Some(true)
                || record.meta == Some(true)
                || COMMAND.is_match(&text));
            if prompt {
                let body = REMINDER.replace_all(&text, "");
                let turn = Turn::new(
                    at,
                    refs(&body),
                    NOTICE.is_match(&text) || body.trim().is_empty(),
                );
                if let Some(closed) = self.open.replace(turn) {
                    grown.closed.push(closed.into());
                }
                return;
            }
        }
        let Some(turn) = self.open.as_mut() else {
            return;
        };
        // The turn runs until the last record before the next prompt: requests, tool results, commands.
        turn.reach(at);
        if record.is("assistant") {
            record.add_to(turn, content, prices);
        } else if record.is("user") {
            for block in content
                .blocks()
                .iter()
                .filter(|block| block.is("tool_result"))
            {
                if let Some(call) = block.tool_use_id.as_deref()
                    && turn.awaits(call)
                {
                    turn.printed(call, &Content::of(block.content).text());
                }
            }
        }
    }

    /// The message ids its own `co msg send` reported sending and its `co msg read` marked read.
    fn tie(&mut self, content: &Content<'_>, grown: &mut SessionGrowth) {
        for block in content.blocks() {
            if block.is("tool_use") && block.name.as_deref() == Some("Bash") {
                let command = block.input.and_then(Raw::command).unwrap_or_default();
                if let Some(call) = block.id()
                    && SEND.is_match(&command)
                {
                    self.sending.insert(call.to_owned());
                }
                for listed in READ.captures_iter(&command) {
                    grown.read.extend(
                        MESSAGE_ID
                            .find_iter(&listed[1])
                            .filter_map(|m| m.as_str().parse::<MessageNumber>().ok()),
                    );
                }
            } else if block.is("tool_result")
                && let Some(call) = block.tool_use_id.as_deref()
                && self.sending.remove(call)
            {
                let text = Content::of(block.content).text();
                grown.sent.extend(
                    SENT.captures_iter(&text)
                        .filter_map(|c| c[1].parse::<MessageNumber>().ok()),
                );
            }
        }
    }
}

/// What a subagent's `.meta.json` says of it, as far as a total reads it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentMeta {
    /// The tool call that launched it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_use: Option<String>,
    /// How deep under the session it runs: 1 for one the session launched.
    #[serde(default)]
    pub depth: u64,
    /// What its description names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named: Vec<String>,
    /// Its description says it reviews.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub review: bool,
}

/// A subagent's `.meta.json` as Claude Code writes it, each field read on its own: one of another type reads as none.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MetaFile<'a> {
    #[serde(default, borrow)]
    tool_use_id: Option<&'a RawValue>,
    #[serde(default, borrow)]
    description: Option<&'a RawValue>,
    #[serde(default, borrow)]
    spawn_depth: Option<&'a RawValue>,
}

impl AgentMeta {
    /// The meta file's text as a total reads it; none for one that is no such object.
    pub fn of(text: &[u8]) -> AgentMeta {
        let meta = object::<MetaFile<'_>>(text).unwrap_or_default();
        let described = meta.description.and_then(Raw::text).unwrap_or_default();
        let depth = meta
            .spawn_depth
            .and_then(|depth| serde_json::from_str::<u64>(depth.get()).ok());
        AgentMeta {
            tool_use: meta.tool_use_id.and_then(Raw::text),
            depth: depth.filter(|depth| *depth != 0).unwrap_or(1),
            named: refs(&described),
            review: REVIEW.is_match(&described),
        }
    }
}

/// What reading a subagent's transcript keeps: its requests and the agents it launched, what its first prompt names,
/// its first and last stamps, and its meta as last read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentRead {
    /// Its requests and tool calls, as one turn.
    #[serde(default)]
    pub turn: Turn,
    /// Its first prompt was read.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub prompted: bool,
    /// What its first prompt names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub first_named: Vec<String>,
    /// Its first prompt says it reviews.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub first_review: bool,
    /// Its first stamp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Timestamp>,
    /// Its last stamp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Timestamp>,
    /// Its meta.
    #[serde(default)]
    pub meta: AgentMeta,
}

impl AgentRead {
    /// Adds one line of the transcript; a line that is no record counts nothing.
    pub fn take(&mut self, line: &[u8], prices: &Prices) {
        let Some(record) = object::<Record<'_>>(line) else {
            return;
        };
        if let Some(at) = record.at() {
            self.start = Some(self.start.map_or(at, |start| start.min(at)));
            self.end = Some(self.end.map_or(at, |end| end.max(at)));
        }
        let content = record.content();
        if record.is("user") {
            if !self.prompted {
                let text = content.text();
                let first = head(&text, FIRST);
                if !first.is_empty() {
                    self.prompted = true;
                    self.first_named = refs(first);
                    self.first_review = REVIEW.is_match(head(first, FIRST_REVIEW));
                }
            }
        } else if record.is("assistant") {
            record.add_to(&mut self.turn, &content, prices);
        }
    }

    /// What its description and first prompt name.
    pub fn named(&self) -> Vec<String> {
        let mut named = self.meta.named.clone();
        named.merge(self.first_named.iter().cloned());
        named
    }

    /// Whether its description or first prompt says it reviews.
    pub fn review(&self) -> bool {
        self.meta.review || self.first_review
    }
}
