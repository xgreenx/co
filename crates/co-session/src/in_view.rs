//! The answers of tools that a conversation has in view, by its transcript: those behind its last compaction.

use std::{
    collections::BTreeSet,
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
    uuid: Option<String>,
    subtype: Option<String>,
    compact_metadata: Option<Compacted>,
    message: Option<Message>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Compacted {
    preserved_messages: Option<Preserved>,
}

/// The last messages before a compaction that stay as they are. Their lines stand before its own.
#[derive(Default, Deserialize)]
struct Preserved {
    #[serde(default)]
    uuids: BTreeSet<String>,
}

#[derive(Deserialize)]
struct Message {
    /// That of the model's answer, whose every block has a line of its own.
    id: Option<String>,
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

/// The model's first answer, as far as a read from the end has come.
struct FirstAnswer {
    id: Option<String>,
    /// The tokens that the model read for it.
    read: u64,
    /// How many answers of tools stand behind its first line.
    behind: usize,
    /// How many of them stand behind the first line of the model's next answer.
    later: usize,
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
    /// All of them: those behind the last compaction in their order, then those that it kept.
    pub answers: Vec<ToolAnswer>,
    /// How many of them stood there before the model's first answer.
    opening: usize,
    /// How many behind those are what the calls of that answer brought.
    first: usize,
    /// The tokens that the model read for that answer; none before it, and where old answers were cleared since.
    pub begins: Option<u64>,
}

impl InView {
    /// Those that the model's first call read.
    pub fn opening(&self) -> &[ToolAnswer] {
        self.answers.get(..self.opening).unwrap_or_default()
    }

    /// Those that the calls of the model's first answer brought.
    pub fn first(&self) -> &[ToolAnswer] {
        let behind = self.answers.get(self.opening..).unwrap_or_default();
        behind.get(..self.first).unwrap_or_default()
    }
}

impl Transcript {
    /// What its conversation has in view, a subagent's left out.
    pub fn in_view(&self) -> io::Result<InView> {
        let file = File::open(self.path())?;
        let end = file.metadata()?.len();
        let mut answers = Vec::new();
        let mut first: Option<FirstAnswer> = None;
        // What the last compaction kept, once its line is read.
        let mut kept: Option<BTreeSet<String>> = None;
        let mut tail = Vec::new();
        for entry in Backwards::<Entry>::before(file, end, &KINDS)? {
            let Entry {
                is_sidechain,
                uuid,
                subtype,
                compact_metadata,
                message,
            } = entry?;
            if is_sidechain {
                continue;
            }
            match subtype.as_deref() {
                Some("compact_boundary") if kept.is_none() => {
                    let preserved =
                        compact_metadata.and_then(|one| one.preserved_messages);
                    let uuids = preserved.unwrap_or_default().uuids;
                    if uuids.is_empty() {
                        break;
                    }
                    kept = Some(uuids);
                    continue;
                }
                Some("microcompact_boundary") if kept.is_none() => {
                    first = None;
                    break;
                }
                Some("compact_boundary" | "microcompact_boundary") => break,
                _ => {}
            }
            let into = match &kept {
                Some(kept) if uuid.is_some_and(|uuid| kept.contains(&uuid)) => &mut tail,
                Some(_) => continue,
                None => &mut answers,
            };
            let Some(Message { id, content, usage }) = message else {
                continue;
            };
            let read = usage.map(|usage| usage.read()).filter(|read| *read > 0);
            if let Some(read) = read.filter(|_| kept.is_none()) {
                let later = first.map_or(0, |next| match next.id == id {
                    true => next.later,
                    false => next.behind,
                });
                first = Some(FirstAnswer {
                    id,
                    read,
                    behind: into.len(),
                    later,
                });
            }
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
                    into.push(ToolAnswer { call, text });
                }
            }
        }
        answers.reverse();
        let opening = first.as_ref().map_or(0, |one| answers.len() - one.behind);
        answers.extend(tail.into_iter().rev());
        Ok(InView {
            opening,
            first: first.as_ref().map_or(0, |one| one.behind - one.later),
            begins: first.map(|one| one.read),
            answers,
        })
    }
}
