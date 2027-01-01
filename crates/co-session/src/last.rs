//! The last steps of a conversation with their words: what was told, said, called and answered.

use std::{
    fs::File,
    io,
};

use co_core::IfThere as _;
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::{
    backwards::Backwards,
    content::Content,
    session::Thread,
    transcript::Transcript,
};

/// The lines that hold a step.
const KINDS: &[&[u8]] = &[br#""type":"user""#, br#""type":"assistant""#];
/// How many of them are read back for the last words that the conversation was told.
const LOOKED: usize = 2_000;

/// One step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Last {
    /// Words that the model was told.
    Told(String),
    /// Words that it said.
    Said(String),
    /// A call.
    Called {
        /// The tool.
        tool: String,
        /// What it was given, the JSON as the transcript has it.
        input: String,
    },
    /// What a call came back with.
    Got {
        /// Its text.
        text: String,
        /// Whether the call failed.
        failed: bool,
    },
}

/// The end of a conversation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LastSteps {
    /// The steps, the newest last.
    pub steps: Vec<Last>,
    /// The last words that it was told, the newest last, which may stand before all of these steps.
    pub told: Vec<String>,
    /// The folder that it stood in.
    pub folder: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    #[serde(rename = "type")]
    kind: Kind,
    #[serde(default)]
    is_sidechain: bool,
    /// Whether Claude Code wrote it, as what a hook says or a skill's text.
    #[serde(default)]
    is_meta: bool,
    /// Whether it sums up what a compaction took away.
    #[serde(default)]
    is_compact_summary: bool,
    #[serde(default)]
    cwd: Option<String>,
    message: Message,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    User,
    Assistant,
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Message {
    /// A text, or a list of [`Block`]s. Raw: a call's input in it is kept as it stands.
    content: Box<RawValue>,
}

/// The fields read of a block, each where its kind has it.
#[derive(Deserialize)]
struct Block {
    #[serde(rename = "type")]
    kind: BlockKind,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    input: Option<Box<RawValue>>,
    #[serde(default)]
    content: Option<Content<Part>>,
    #[serde(default)]
    is_error: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum BlockKind {
    Text,
    ToolUse,
    ToolResult,
    #[serde(other)]
    Other,
}

/// A part of what a call came back with.
#[derive(Deserialize)]
struct Part {
    #[serde(default)]
    text: Option<String>,
}

impl Content<Part> {
    fn text(self) -> String {
        match self {
            Content::Text(text) => text,
            Content::Blocks(parts) => {
                let texts = parts.into_iter().filter_map(|part| part.text);
                texts.collect::<Vec<_>>().join("\n")
            }
        }
    }
}

impl Kind {
    /// The step that `text` of this one is; none where it is empty.
    fn words(self, text: String) -> Option<Last> {
        (!text.trim().is_empty()).then_some(match self {
            Kind::User => Last::Told(text),
            Kind::Assistant | Kind::Other => Last::Said(text),
        })
    }
}

impl Line {
    /// Its steps in their order; none of a content of another shape.
    fn steps(self) -> Vec<Last> {
        let content = self.message.content.get();
        if let Ok(text) = serde_json::from_str::<String>(content) {
            return self.kind.words(text).into_iter().collect();
        }
        let blocks = serde_json::from_str::<Vec<Block>>(content).unwrap_or_default();
        let steps = blocks.into_iter().filter_map(|block| match block.kind {
            BlockKind::Text => self.kind.words(block.text?),
            BlockKind::ToolUse => Some(Last::Called {
                tool: block.name?,
                input: block.input?.get().to_owned(),
            }),
            BlockKind::ToolResult => Some(Last::Got {
                text: block.content.map(Content::text).unwrap_or_default(),
                failed: block.is_error.unwrap_or_default(),
            }),
            BlockKind::Other => None,
        });
        steps.collect()
    }
}

impl Transcript {
    /// The `most` last steps of `thread` in the first `length` bytes, which end with a whole line, and the `told` last words that it
    /// was told. None of a transcript that is gone.
    pub fn last_steps(
        &self,
        thread: &Thread,
        length: u64,
        most: usize,
        told: usize,
    ) -> io::Result<LastSteps> {
        let Some(file) = File::open(self.path()).if_there()? else {
            return Ok(LastSteps::default());
        };
        let mut last = LastSteps::default();
        // A subagent's own transcript marks each of its lines so.
        let is_sub = *thread != Thread::Main;
        for line in Backwards::<Line>::before(file, length, KINDS)?.take(LOOKED) {
            let mut line = line?;
            if line.kind == Kind::Other || line.is_sidechain != is_sub {
                continue;
            }
            last.folder = last.folder.or(line.cwd.take());
            let is_told = !line.is_meta && !line.is_compact_summary;
            for step in line.steps().into_iter().rev() {
                if let Last::Told(words) = &step
                    && is_told
                    && last.told.len() < told
                {
                    last.told.push(words.clone());
                }
                if last.steps.len() < most {
                    last.steps.push(step);
                }
            }
            if last.steps.len() == most && last.told.len() == told {
                break;
            }
        }
        last.steps.reverse();
        last.told.reverse();
        Ok(last)
    }
}
