//! Calls of a command that stand in a conversation with what they printed, though no model made them.

use std::{
    fs,
    io,
};

use jiff::Timestamp;
use memchr::{
    memmem,
    memrchr,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    content::Content,
    transcript::Transcript,
};

/// The tool that a command runs in.
const TOOL: &str = "Bash";

/// A command and what it printed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownCall {
    /// The command.
    pub command: String,
    /// What it printed.
    pub printed: String,
}

/// What every new line of one conversation says.
#[derive(Clone, Copy, Debug)]
pub struct LineOf<'l> {
    /// The conversation's name.
    pub conversation: &'l str,
    /// The folder of its chat.
    pub folder: &'l str,
    /// The moment.
    pub at: Timestamp,
}

/// A line that lies there, as far as it tells what the next one hangs on.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Lies {
    uuid: Option<String>,
    #[serde(default)]
    is_sidechain: bool,
    message: Option<Says>,
}

/// What a line hangs on.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hangs {
    parent_uuid: String,
}

#[derive(Deserialize)]
struct Says {
    content: Option<Content<Kind>>,
}

#[derive(Deserialize)]
struct Kind {
    #[serde(rename = "type")]
    kind: String,
}

impl Says {
    /// Whether it calls a tool.
    fn calls(&self) -> bool {
        match &self.content {
            Some(Content::Blocks(blocks)) => {
                blocks.iter().any(|block| block.kind == "tool_use")
            }
            Some(Content::Text(_)) | None => false,
        }
    }
}

/// A new line, in the fields that Claude Code reads a conversation by.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Line<'l> {
    parent_uuid: &'l str,
    is_sidechain: bool,
    #[serde(rename = "type")]
    kind: &'static str,
    message: Message<'l>,
    uuid: &'l str,
    #[serde(
        rename = "sourceToolAssistantUUID",
        skip_serializing_if = "Option::is_none"
    )]
    source: Option<&'l str>,
    timestamp: String,
    user_type: &'static str,
    cwd: &'l str,
    session_id: &'l str,
}

/// What a line says. The call has no `usage`: the last one in the file tells how long the conversation is.
#[derive(Serialize)]
#[serde(untagged)]
enum Message<'l> {
    Call {
        id: String,
        #[serde(rename = "type")]
        kind: &'static str,
        role: &'static str,
        content: [Block<'l>; 1],
        stop_reason: &'static str,
        stop_sequence: Option<&'static str>,
    },
    Result {
        role: &'static str,
        content: [Block<'l>; 1],
    },
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block<'l> {
    ToolUse {
        id: &'l str,
        name: &'static str,
        input: Input<'l>,
    },
    ToolResult {
        tool_use_id: &'l str,
        content: &'l str,
        is_error: bool,
    },
}

#[derive(Serialize)]
struct Input<'l> {
    command: &'l str,
}

impl LineOf<'_> {
    /// The id of the line `number` of those that are laid at this moment, from 1 on.
    fn id(self, number: usize) -> String {
        format!(
            "{number:08x}-0000-4000-8000-{:012x}",
            self.at.as_millisecond()
        )
    }

    /// The lines of `calls`, each with its result, the first of which hangs on `parent`.
    fn lines(self, calls: &[ShownCall], mut parent: String) -> io::Result<Vec<u8>> {
        let mut text = Vec::new();
        let moment = self.at.as_millisecond();
        for (number, ShownCall { command, printed }) in calls.iter().enumerate() {
            let id = format!("toolu_{moment}n{number}");
            let [called, answered] =
                [2 * number + 1, 2 * number + 2].map(|line| self.id(line));
            let line = |kind, message| Line {
                parent_uuid: "",
                is_sidechain: false,
                kind,
                message,
                uuid: "",
                source: None,
                timestamp: format!("{:.3}", self.at),
                user_type: "external",
                cwd: self.folder,
                session_id: self.conversation,
            };
            let call = Line {
                parent_uuid: &parent,
                uuid: &called,
                ..line(
                    "assistant",
                    Message::Call {
                        id: format!("msg_{moment}n{number}"),
                        kind: "message",
                        role: "assistant",
                        content: [Block::ToolUse {
                            id: &id,
                            name: TOOL,
                            input: Input { command },
                        }],
                        stop_reason: "tool_use",
                        stop_sequence: None,
                    },
                )
            };
            let result = Line {
                parent_uuid: &called,
                uuid: &answered,
                source: Some(&called),
                ..line(
                    "user",
                    Message::Result {
                        role: "user",
                        content: [Block::ToolResult {
                            tool_use_id: &id,
                            content: printed,
                            is_error: false,
                        }],
                    },
                )
            };
            for line in [call, result] {
                serde_json::to_writer(&mut text, &line)?;
                text.push(b'\n');
            }
            parent = answered;
        }
        Ok(text)
    }
}

impl Transcript {
    /// Whether the calls that were laid at the moment of `of` stand in it.
    pub fn has_calls(&self, of: LineOf<'_>) -> io::Result<bool> {
        let text = fs::read(self.path())?;
        Ok(memmem::find(&text, of.id(1).as_bytes()).is_some())
    }

    /// How many bytes it has where it ends with `calls` as they were laid at the moment of `of`; none where others were laid
    /// then, or where something follows them.
    pub fn ends_with(
        &self,
        calls: &[ShownCall],
        of: LineOf<'_>,
    ) -> io::Result<Option<u64>> {
        let text = fs::read(self.path())?;
        let Some(first) = memmem::find(&text, of.id(1).as_bytes()) else {
            return Ok(None);
        };
        let start = memrchr(b'\n', &text[..first]).map_or(0, |end| end + 1);
        let mut lines = text[start..].split(|byte| *byte == b'\n');
        let line = lines.next().unwrap_or_default();
        let Hangs { parent_uuid } = serde_json::from_slice(line)?;
        let same = text[start..] == of.lines(calls, parent_uuid)?;
        let length = u64::try_from(text.len()).map_err(io::Error::other)?;
        Ok(same.then_some(length))
    }

    /// The transcript's text with `calls` behind it, each with its result; none where its last call has no result yet, or where
    /// it has no line that the first could hang on.
    pub fn with_calls(
        &self,
        calls: &[ShownCall],
        of: LineOf<'_>,
    ) -> io::Result<Option<Vec<u8>>> {
        let mut text = fs::read(self.path())?;
        let mut parent = None;
        let mut last = None;
        for line in text.rsplit(|byte| *byte == b'\n') {
            // A line of another kind hangs on nothing.
            let Ok(lies) = serde_json::from_slice::<Lies>(line) else {
                continue;
            };
            if lies.is_sidechain {
                continue;
            }
            parent = parent.or(lies.uuid);
            last = last.or(lies.message);
            if parent.is_some() && last.is_some() {
                break;
            }
        }
        let Some(parent) = parent.filter(|_| !last.is_some_and(|last| last.calls()))
        else {
            return Ok(None);
        };
        if !text.ends_with(b"\n") {
            text.push(b'\n');
        }
        text.extend(of.lines(calls, parent)?);
        Ok(Some(text))
    }
}
