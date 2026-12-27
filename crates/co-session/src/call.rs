//! The tool call a session's turn waits on, read from the end of its transcript.

use std::{
    collections::BTreeSet,
    fs::File,
    io,
};

use co_core::{
    IfThere as _,
    Lenient,
};
use serde::Deserialize;

use crate::{
    backwards::Backwards,
    content::Content,
    refusal::ANSWER,
    transcript::Transcript,
};

/// The field each line of a tool's result carries.
const RESULT: &[u8] = br#""tool_result""#;

/// A tool call of the model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    /// The tool's name.
    pub tool: String,
    /// The command line it runs; none for a tool that runs none.
    pub command: Option<String>,
}

/// The fields read of a transcript's entry.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    #[serde(default)]
    is_sidechain: bool,
    message: Message,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    content: Content<Block>,
}

/// One block of a message: a call, its result, or another kind.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    ToolUse {
        id: String,
        name: String,
        #[serde(default)]
        input: Input,
    },
    ToolResult {
        tool_use_id: String,
    },
    #[serde(other)]
    Other,
}

/// What a call gives its tool.
#[derive(Default, Deserialize)]
struct Input {
    #[serde(default, deserialize_with = "Lenient::option")]
    command: Option<String>,
}

impl Transcript {
    /// The first call of the model's last message that has no result yet: the one a question in the session's window
    /// holds up. None where each has one, and of a transcript removed before the read.
    pub fn open_call(&self) -> io::Result<Option<Call>> {
        let Some(file) = File::open(self.path()).if_there()? else {
            return Ok(None);
        };
        let end = file.metadata()?.len();
        let mut answered = BTreeSet::new();
        let mut last = None;
        let mut open = None;
        for entry in Backwards::<Entry>::before(file, end, &[ANSWER, RESULT])? {
            let Entry {
                is_sidechain,
                message,
            } = entry?;
            if is_sidechain {
                continue;
            }
            if let Some(id) = message.id {
                if last.as_ref().is_some_and(|last| *last != id) {
                    break;
                }
                last = Some(id);
            }
            let Content::Blocks(blocks) = message.content else {
                continue;
            };
            for block in blocks.into_iter().rev() {
                match block {
                    Block::ToolResult { tool_use_id } => {
                        answered.insert(tool_use_id);
                    }
                    Block::ToolUse { id, name, input } if !answered.contains(&id) => {
                        open = Some(Call {
                            tool: name,
                            command: input.command,
                        });
                    }
                    Block::ToolUse { .. } | Block::Other => {}
                }
            }
        }
        Ok(open)
    }
}
