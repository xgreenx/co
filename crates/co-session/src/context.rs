//! A conversation's last call of the model, by its transcript: how much of its context it holds, and when that was.

use std::{
    fs::File,
    io,
};

use jiff::Timestamp;
use serde::Deserialize;

use crate::{
    backwards::Backwards,
    transcript::Transcript,
};

/// The entry that a compaction writes: what comes after it is the shorter conversation.
const COMPACTED: &str = "compact_boundary";

/// An answer of the model, or the boundary of a compaction.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answered {
    /// Whether a subagent's: it has a context of its own.
    #[serde(default)]
    is_sidechain: bool,
    timestamp: Option<Timestamp>,
    subtype: Option<String>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    usage: Usage,
}

/// The tokens of one call.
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

/// A call of the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    /// The tokens that the model read in it.
    pub tokens: u64,
    /// When it answered; none where the line does not say.
    pub at: Option<Timestamp>,
    /// Whether the conversation was compacted since, so that the next call reads fewer.
    pub is_compacted: bool,
}

impl Transcript {
    /// The tokens that the model read in the conversation's last call; none before the first one, or the first after a
    /// compaction.
    pub fn context(&self) -> io::Result<Option<u64>> {
        let call = self.last_call()?.filter(|call| !call.is_compacted);
        Ok(call.map(|call| call.tokens))
    }

    /// The conversation's last call of the model, a subagent's left out; none before the first one.
    pub fn last_call(&self) -> io::Result<Option<Call>> {
        let file = File::open(self.path())?;
        let end = file.metadata()?.len();
        let kinds: [&[u8]; 2] = [br#""usage""#, br#""compact_boundary""#];
        let mut is_compacted = false;
        for answered in Backwards::<Answered>::before(file, end, &kinds)? {
            let Answered {
                is_sidechain,
                timestamp: at,
                subtype,
                message,
            } = answered?;
            if is_sidechain {
                continue;
            }
            is_compacted |= subtype.as_deref() == Some(COMPACTED);
            if let Some(message) = message {
                let Usage {
                    input_tokens,
                    cache_read_input_tokens,
                    cache_creation_input_tokens,
                } = message.usage;
                let read = input_tokens.saturating_add(cache_read_input_tokens);
                let tokens = read.saturating_add(cache_creation_input_tokens);
                return Ok(Some(Call {
                    tokens,
                    at,
                    is_compacted,
                }));
            }
        }
        Ok(None)
    }
}
