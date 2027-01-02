//! The answers of tools that a conversation has in view, by its transcript: those behind its last compaction.

use std::{
    fs::File,
    io,
};

use serde::{
    Deserialize,
    de::IgnoredAny,
};

use crate::{
    backwards::Backwards,
    transcript::Transcript,
};

/// What a line holds that is read here. A text that quotes one has its quotes escaped.
const KINDS: [&[u8]; 4] = [
    br#""type":"tool_result""#,
    br#""usage""#,
    br#""subtype":"compact_boundary""#,
    br#""subtype":"microcompact_boundary""#,
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    /// Whether a subagent's: it has a context of its own.
    #[serde(default)]
    is_sidechain: bool,
    subtype: Option<String>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    content: Option<Content>,
    usage: Option<Usage>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Blocks(Vec<Block>),
    Other(IgnoredAny),
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    ToolResult {
        tool_use_id: String,
        content: Option<Said>,
    },
    #[serde(other)]
    Other,
}

/// What a tool said, as a text or in parts.
#[derive(Deserialize)]
#[serde(untagged)]
enum Said {
    Text(String),
    Parts(Vec<Part>),
    Other(IgnoredAny),
}

#[derive(Deserialize)]
struct Part {
    text: Option<String>,
}

impl Said {
    fn text(self) -> String {
        match self {
            Said::Text(text) => text,
            Said::Parts(parts) => {
                parts.into_iter().filter_map(|part| part.text).collect()
            }
            Said::Other(_) => String::new(),
        }
    }
}

/// The tokens of a call. Claude Code writes zeros into the lines that no model answered.
#[derive(Deserialize)]
#[expect(clippy::struct_field_names, reason = "Claude Code's own names")]
struct Usage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    cache_read_input_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
}

impl Usage {
    fn read(&self) -> u64 {
        self.input_tokens
            .saturating_add(self.cache_read_input_tokens)
            .saturating_add(self.cache_creation_input_tokens)
    }
}

/// What a tool answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolAnswer {
    /// The id of its call.
    pub call: String,
    /// The text.
    pub text: String,
}

/// The answers of tools that a conversation has in view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InView {
    /// All of them, in their order.
    pub answers: Vec<ToolAnswer>,
    /// How many of them stood there before the model's first answer.
    opening: usize,
    /// The tokens that the model read for that answer; none before it, and where old answers were cleared since.
    pub begins: Option<u64>,
    /// Whether a compaction took what stood before them, of all or of the old answers alone.
    pub is_compacted: bool,
}

impl InView {
    /// Those that the model's first call read.
    pub fn opening(&self) -> &[ToolAnswer] {
        self.answers.get(..self.opening).unwrap_or_default()
    }
}

impl Transcript {
    /// What its conversation has in view, a subagent's left out.
    pub fn in_view(&self) -> io::Result<InView> {
        let file = File::open(self.path())?;
        let end = file.metadata()?.len();
        let mut answers = Vec::new();
        // The model's first answer as far as it is read, with how many stand behind it.
        let mut first = None;
        let mut is_compacted = false;
        for entry in Backwards::<Entry>::before(file, end, &KINDS)? {
            let Entry {
                is_sidechain,
                subtype,
                message,
            } = entry?;
            if is_sidechain {
                continue;
            }
            match subtype.as_deref() {
                Some("compact_boundary") => {
                    is_compacted = true;
                    break;
                }
                Some("microcompact_boundary") => {
                    is_compacted = true;
                    first = None;
                    break;
                }
                _ => {}
            }
            let Some(Message { content, usage }) = message else {
                continue;
            };
            let read = usage.map(|usage| usage.read()).filter(|read| *read > 0);
            first = read.map(|read| (read, answers.len())).or(first);
            let Some(Content::Blocks(blocks)) = content else {
                continue;
            };
            for block in blocks.into_iter().rev() {
                if let Block::ToolResult {
                    tool_use_id: call,
                    content,
                } = block
                {
                    let text = content.map(Said::text).unwrap_or_default();
                    answers.push(ToolAnswer { call, text });
                }
            }
        }
        answers.reverse();
        Ok(InView {
            opening: first.map_or(0, |(_, behind)| answers.len() - behind),
            begins: first.map(|(read, _)| read),
            answers,
            is_compacted,
        })
    }
}
