//! What a member writes and does in its session, one step for each. A command, an output, a file's content, a prompt
//! and a thought have no field here.

use std::{
    fs::File,
    io,
    path::Path,
};

use co_core::{
    IfThere as _,
    Lenient,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    de::DeserializeOwned,
};

use crate::{
    backwards::Backwards,
    content::Content,
    place::Place,
    refusal::{
        ANSWER,
        is_synthetic,
    },
    transcript::Transcript,
    turns::APART,
};

/// What a read of a member's steps found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Steps {
    /// The steps, in the transcript's order.
    pub steps: Vec<Step>,
    /// How many lines that may hold a step do not parse as one.
    pub broken: usize,
}

impl Steps {
    /// How many of `newest`, the newest first, reach past `most` of them to one with a text; none where no such one is
    /// among them.
    fn reach(newest: &[Step], most: usize) -> Option<usize> {
        let before = newest.get(most..)?;
        let text = before.iter().position(|step| step.did.has_text())?;
        Some(most + text + 1)
    }
}

/// One thing the member wrote or did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// When.
    pub at: Timestamp,
    /// What.
    pub did: Did,
}

/// What a step is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Did {
    /// It wrote this text.
    Said(String),
    /// It ran a command, by the description it gave.
    Ran(Option<String>),
    /// It read the file of this name.
    Read(String),
    /// It changed the file of this name.
    Changed(String),
    /// It used another tool.
    Used(Tool),
}

/// A tool told by its kind alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// A search in files or tools.
    Search,
    /// A search or a page of the web.
    Web,
    /// A subagent.
    Helper,
    /// Any other.
    Other,
}

/// A transcript's line, read further only where the model wrote it. Without a `Debug`, as it holds the line's text.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Line<B> {
    Assistant(Answer<B>),
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer<B> {
    timestamp: String,
    #[serde(default)]
    is_sidechain: bool,
    #[serde(default)]
    is_meta: bool,
    #[serde(default)]
    is_api_error_message: bool,
    message: Message<B>,
}

/// What the model answered, or a part of it: a transcript writes one line for each block, all with the id of the answer.
#[derive(Deserialize)]
pub(crate) struct Message<B> {
    #[serde(default)]
    pub(crate) id: Option<String>,
    model: Option<String>,
    pub(crate) content: Content<B>,
}

/// One block of an answer: its text, a call, or another kind.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    Text {
        text: String,
    },
    ToolUse {
        name: String,
        #[serde(default)]
        input: Lenient<Input>,
    },
    #[serde(other)]
    Other,
}

/// What a step tells of a call's input.
#[derive(Default, Deserialize)]
struct Input {
    #[serde(default, deserialize_with = "Lenient::option")]
    description: Option<String>,
    #[serde(default, alias = "notebook_path", deserialize_with = "Lenient::option")]
    file_path: Option<String>,
}

/// What the member itself wrote from a moment on, the newest first.
pub(crate) struct Own<'a, B> {
    lines: Backwards<'a, Line<B>>,
    since: Timestamp,
    /// How many lines that may hold an answer do not parse as one.
    pub(crate) broken: usize,
}

impl<B: DeserializeOwned> Own<'_, B> {
    /// Of `transcript`, from `since` on. Its unfinished last line waits for the next read. None of one that is gone.
    pub(crate) fn of(
        transcript: &Transcript,
        since: Timestamp,
    ) -> io::Result<Option<Self>> {
        let Some(file) = File::open(transcript.path()).if_there()? else {
            return Ok(None);
        };
        let end = Place::end(&file)?.offset;
        Ok(Some(Own {
            lines: Backwards::before(file, end, &[ANSWER])?,
            since,
            broken: 0,
        }))
    }

    /// The next answer back, with when it was written.
    pub(crate) fn answer(&mut self) -> io::Result<Option<(Timestamp, Message<B>)>> {
        while let Some(line) = self.lines.line()? {
            let answer = match line {
                Ok(Line::Assistant(answer)) => answer,
                Ok(Line::Other) => continue,
                Err(_) => {
                    self.broken += 1;
                    continue;
                }
            };
            let Ok(at) = answer.timestamp.parse::<Timestamp>() else {
                self.broken += 1;
                continue;
            };
            if at.duration_until(self.since) > APART {
                break;
            }
            if at >= self.since && answer.is_own() {
                return Ok(Some((at, answer.message)));
            }
        }
        Ok(None)
    }
}

impl<B> Answer<B> {
    /// Whether the member itself wrote it: no subagent, and not Claude Code in its place.
    fn is_own(&self) -> bool {
        !self.is_sidechain
            && !self.is_meta
            && !is_synthetic(self.is_api_error_message, self.message.model.as_deref())
    }
}

impl Content<Block> {
    fn did(self) -> Vec<Did> {
        match self {
            Content::Text(text) => Did::said(text).into_iter().collect(),
            Content::Blocks(blocks) => {
                blocks.into_iter().filter_map(Block::did).collect()
            }
        }
    }
}

impl Block {
    fn did(self) -> Option<Did> {
        match self {
            Block::Text { text } => Did::said(text),
            Block::ToolUse { name, input } => {
                Some(Did::called(&name, input.into_option().unwrap_or_default()))
            }
            Block::Other => None,
        }
    }
}

impl Did {
    /// Whether it carries words: of the member's own, or a file's name.
    pub fn has_text(&self) -> bool {
        !matches!(self, Self::Used(_) | Self::Ran(None))
    }

    fn said(text: String) -> Option<Self> {
        (!text.trim().is_empty()).then_some(Self::Said(text))
    }

    /// A call of the tool `name`. One on a file that its input does not name is told by its kind.
    fn called(name: &str, input: Input) -> Self {
        let file = || {
            let path = input.file_path.as_deref()?;
            Some(Path::new(path).file_name()?.to_string_lossy().into_owned())
        };
        let told = match name {
            "Bash" => return Self::Ran(input.description),
            "Read" => file().map(Self::Read),
            "Edit" | "Write" | "NotebookEdit" => file().map(Self::Changed),
            _ => None,
        };
        told.unwrap_or_else(|| Self::Used(Tool::of(name)))
    }
}

impl Tool {
    fn of(name: &str) -> Self {
        match name {
            "Grep" | "Glob" | "ToolSearch" => Self::Search,
            "WebFetch" | "WebSearch" => Self::Web,
            "Agent" | "Task" | "Workflow" => Self::Helper,
            _ => Self::Other,
        }
    }
}

impl Transcript {
    /// The member's newest steps from `since` on, read from the transcript's end: `most` of them, and those before down to
    /// the last one with a text, where there are more. Its unfinished last line waits for the next read. None of a transcript
    /// that is gone.
    pub fn steps(&self, since: Timestamp, most: usize) -> io::Result<Option<Steps>> {
        let Some(mut own) = Own::of(self, since)? else {
            return Ok(None);
        };
        let mut found = Steps::default();
        while Steps::reach(&found.steps, most).is_none() {
            let Some((at, message)) = own.answer()? else {
                break;
            };
            let did = message.content.did().into_iter().rev();
            found.steps.extend(did.map(|did| Step { at, did }));
        }
        found.broken = own.broken;
        if let Some(reach) = Steps::reach(&found.steps, most) {
            found.steps.truncate(reach);
        }
        found.steps.reverse();
        Ok(Some(found))
    }
}
