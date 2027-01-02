//! A line of a Claude Code transcript, the fields the triggers read, and the events it brings.

use std::{
    collections::HashMap,
    io::{
        self,
        BufRead,
    },
};

use co_session::{
    Added,
    Content,
};
use jiff::Timestamp;
use serde::Deserialize;

use crate::cmd::hook::{
    call::{
        ToolCall,
        ToolInput,
        ToolResponse,
    },
    triggers::{
        called::Call,
        event::Event,
    },
};

/// A transcript read one line at a time, each call held until its result.
pub(crate) struct Lines<R> {
    /// The transcript.
    reader: R,
    /// How many lines are read.
    pub(crate) read: usize,
    /// The calls read whose results are not, by call id, with their line.
    pub(crate) pending: HashMap<String, (usize, Used)>,
    /// The line read last.
    buffer: Vec<u8>,
}

impl<R: BufRead> Lines<R> {
    /// The lines of `reader`, none read yet.
    pub(crate) fn of(reader: R) -> Lines<R> {
        Lines {
            reader,
            read: 0,
            pending: HashMap::new(),
            buffer: Vec::new(),
        }
    }

    /// Reads the next line; false past the last one.
    pub(crate) fn step(&mut self) -> io::Result<bool> {
        self.buffer.clear();
        let more = self.reader.read_until(b'\n', &mut self.buffer)? > 0;
        self.read += usize::from(more);
        Ok(more)
    }

    /// The line read last as an entry; none when it is none.
    pub(crate) fn entry(&self) -> Option<Entry> {
        serde_json::from_slice(&self.buffer).ok()
    }
}

/// A transcript line, the fields the triggers read.
#[derive(Deserialize)]
pub(crate) struct Entry {
    /// Who wrote the line.
    #[serde(rename = "type")]
    kind: Kind,
    /// What the line says, absent on Claude Code's own records.
    #[serde(default)]
    message: Option<Message>,
    /// Who started the turn: a person's prompt reads `human`.
    #[serde(default)]
    origin: Option<Origin>,
    /// Text Claude Code adds to a turn, such as a hook's output.
    #[serde(default, rename = "isMeta")]
    meta: bool,
    /// The summary that opens a compacted conversation.
    #[serde(default, rename = "isCompactSummary")]
    summary: bool,
    /// Its id.
    #[serde(default)]
    pub(crate) uuid: Option<String>,
    /// When it was written.
    #[serde(default)]
    pub(crate) timestamp: Option<Timestamp>,
    /// What Claude Code put beside a turn, absent on every other line.
    #[serde(default)]
    attachment: Option<Attachment>,
}

/// What Claude Code puts beside a turn.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Attachment {
    /// What a hook added.
    HookAdditionalContext {
        /// Its texts.
        content: Vec<String>,
    },
    /// Anything else, such as a file.
    #[serde(other)]
    Other,
}

impl Entry {
    /// The entry's events: each result of a pending call, each company message a result or a hook brings, and a
    /// person's prompt with the reply before it; an assistant
    /// entry's calls wait in `pending`, its words in `said`. Only user and assistant entries count: Claude Code's own
    /// records repeat messages already read.
    pub(crate) fn events(
        self,
        line: usize,
        pending: &mut HashMap<String, (usize, Used)>,
        said: &mut Option<(usize, String)>,
    ) -> Vec<Event> {
        let human = self.origin.is_some_and(|origin| origin.kind == "human")
            && !self.meta
            && !self.summary;
        let blocks = match self.message.map(|message| message.content) {
            Some(Content::Blocks(blocks)) => blocks,
            Some(Content::Text(text)) => vec![Block::Text { text }],
            None => Vec::new(),
        };
        let mut events = Vec::new();
        if let Some(Attachment::HookAdditionalContext { content }) = self.attachment {
            events.extend(
                content
                    .iter()
                    .flat_map(|added| Event::messages(added, line)),
            );
        }
        for block in blocks {
            match (&self.kind, block) {
                (Kind::Assistant, Block::ToolUse { id, name, input }) => {
                    pending.insert(id, (line, Used { name, input }));
                }
                (
                    Kind::User,
                    Block::ToolResult {
                        tool_use_id,
                        content,
                        is_error,
                    },
                ) => {
                    if let Some((used_at, used)) = pending.remove(&tool_use_id) {
                        let output = content.map(Answer::text).unwrap_or_default();
                        events.extend(used.call(output, is_error).events(used_at, line));
                    }
                }
                (Kind::Assistant, Block::Text { text }) => *said = Some((line, text)),
                (Kind::User, Block::Text { text })
                    if human && !text.starts_with("<system-reminder>") =>
                {
                    events.extend(said.take().map(|(at, reply)| Event::Reply {
                        line: at,
                        delivered: line,
                        text: reply,
                    }));
                    events.push(Event::Prompt { line, text });
                }
                _ => {}
            }
        }
        events
    }
}

/// Who wrote a transcript line.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    /// A person, a tool's result, or Claude Code speaking for the conversation.
    User,
    /// The model.
    Assistant,
    /// A record of Claude Code's own, such as `api-request-blob`, the messages of a request sent again to the model.
    #[serde(other)]
    Other,
}

/// Who started a turn.
#[derive(Deserialize)]
struct Origin {
    /// `human` for a person's prompt.
    kind: String,
}

/// A transcript entry's message.
#[derive(Deserialize)]
struct Message {
    /// Its words or its blocks.
    content: Content<Block>,
}

/// A block of a message.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    /// Words.
    Text {
        /// The words.
        text: String,
    },
    /// A tool call.
    ToolUse {
        /// The id its result names.
        id: String,
        /// The tool.
        name: String,
        /// What the call gives the tool.
        input: Box<Input>,
    },
    /// A tool's result.
    ToolResult {
        /// The call it answers.
        tool_use_id: String,
        /// What the tool answered.
        #[serde(default)]
        content: Option<Answer>,
        /// Whether the call failed.
        #[serde(default)]
        is_error: bool,
    },
    /// Any other block, such as thinking or an image.
    #[serde(other)]
    Other,
}

/// What a call gives its tool: `co hook post`'s fields and a ToolSearch call's search.
#[derive(Deserialize)]
struct Input {
    /// `co hook post`'s fields.
    #[serde(flatten)]
    given: ToolInput,
    /// A ToolSearch call's search.
    #[serde(default)]
    query: Option<String>,
}

/// A call read, waiting for its result.
pub(crate) struct Used {
    /// The tool.
    name: String,
    /// What the call gives it.
    input: Box<Input>,
}

impl Used {
    /// `line` without the number that a search or a read wrote before it.
    fn unnumbered(line: &str) -> &str {
        let digits = line.trim_start();
        let behind = digits.trim_start_matches(|sign: char| sign.is_ascii_digit());
        let is_numbered = behind.len() < digits.len();
        let said = behind.strip_prefix([':', '-', '\t']);
        said.filter(|_| is_numbered).unwrap_or(line)
    }

    /// The call with `output`, its result's text, which is the error of a call that `failed`.
    fn call(self, output: String, failed: bool) -> Call {
        let (output, error) = if failed {
            (None, Some(output))
        } else {
            (Some(output), None)
        };
        Call {
            tool: ToolCall {
                tool_name: self.name,
                tool_input: self.input.given,
                tool_response: output.map(|output| ToolResponse {
                    stdout: Some(Added::without(output, |line| Used::unnumbered(line))),
                    ..ToolResponse::default()
                }),
                error,
            },
            query: self.input.query,
            disk: None,
        }
    }
}

/// A tool's answer: plain text, or blocks of text and images.
#[derive(Deserialize)]
struct Answer(Content<AnswerBlock>);

impl Answer {
    /// The answer's text, its blocks' joined by lines.
    fn text(self) -> String {
        match self.0 {
            Content::Text(text) => text,
            Content::Blocks(blocks) => blocks
                .into_iter()
                .filter_map(|block| block.text)
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }
}

/// One block of a tool's answer.
#[derive(Deserialize)]
struct AnswerBlock {
    /// Its text, absent on an image.
    #[serde(default)]
    text: Option<String>,
}
