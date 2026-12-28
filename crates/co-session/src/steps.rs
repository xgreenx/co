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
use serde::Deserialize;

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
enum Line {
    Assistant(Answer),
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    timestamp: String,
    #[serde(default)]
    is_sidechain: bool,
    #[serde(default)]
    is_meta: bool,
    #[serde(default)]
    is_api_error_message: bool,
    message: Message,
}

#[derive(Deserialize)]
struct Message {
    model: Option<String>,
    content: Content<Block>,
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

impl Answer {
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
        let Some(file) = File::open(self.path()).if_there()? else {
            return Ok(None);
        };
        let end = Place::end(&file)?.offset;
        let mut lines = Backwards::<Line>::before(file, end, &[ANSWER])?;
        let mut found = Steps::default();
        while Steps::reach(&found.steps, most).is_none() {
            let Some(line) = lines.line()? else {
                break;
            };
            let answer = match line {
                Ok(Line::Assistant(answer)) => answer,
                Ok(Line::Other) => continue,
                Err(_) => {
                    found.broken += 1;
                    continue;
                }
            };
            let Ok(at) = answer.timestamp.parse::<Timestamp>() else {
                found.broken += 1;
                continue;
            };
            if at.duration_until(since) > APART {
                break;
            }
            if at >= since && answer.is_own() {
                let did = answer.message.content.did().into_iter().rev();
                found.steps.extend(did.map(|did| Step { at, did }));
            }
        }
        if let Some(reach) = Steps::reach(&found.steps, most) {
            found.steps.truncate(reach);
        }
        found.steps.reverse();
        Ok(Some(found))
    }
}
