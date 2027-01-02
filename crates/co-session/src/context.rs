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

/// How Claude Code names the error of a call whose conversation is longer than the model takes.
const TOO_LONG: &str = "prompt_too_long";

/// What the lines of [`Answered`] hold.
const KINDS: [&[u8]; 2] = [br#""usage""#, br#""compact_boundary""#];

/// An answer of the model, or the boundary of a compaction.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answered {
    /// Whether a subagent's: it has a context of its own.
    #[serde(default)]
    is_sidechain: bool,
    timestamp: Option<Timestamp>,
    subtype: Option<String>,
    /// Why the call failed.
    api_error: Option<String>,
    message: Option<Message>,
}

impl Answered {
    /// What the model read; none for an answer that Claude Code wrote itself, such as that of a failed call, whose usage is 0.
    fn read(&self) -> Option<u64> {
        let read = self.message.as_ref()?.usage.read();
        (read > 0).then_some(read)
    }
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

impl Usage {
    /// What the model read.
    fn read(&self) -> u64 {
        let Usage {
            input_tokens,
            cache_read_input_tokens,
            cache_creation_input_tokens,
        } = *self;
        let read = input_tokens.saturating_add(cache_read_input_tokens);
        read.saturating_add(cache_creation_input_tokens)
    }
}

/// How large a conversation is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextSize {
    /// The tokens that the model read in its last call; none before the first one, or the first after a compaction.
    pub read: Option<u64>,
    /// The bytes that its transcript has from that call on, or from the compaction: what the next call reads besides.
    pub since: u64,
    /// Whether the model refused a call since, as the conversation is longer than it takes.
    pub is_too_long: bool,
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

    /// How large the conversation is, a subagent's calls left out.
    pub fn size(&self) -> io::Result<ContextSize> {
        let file = File::open(self.path())?;
        let end = file.metadata()?.len();
        let mut lines = Backwards::<Answered>::before(file, end, &KINDS)?;
        let mut is_too_long = false;
        while let Some(answered) = lines.next() {
            let answered = answered?;
            let is_compacted = answered.subtype.as_deref() == Some(COMPACTED);
            let read = answered.read().filter(|_| !is_compacted);
            if answered.is_sidechain {
                continue;
            }
            if !is_compacted && read.is_none() {
                is_too_long |= answered.api_error.as_deref() == Some(TOO_LONG);
                continue;
            }
            return Ok(ContextSize {
                read,
                since: end.saturating_sub(lines.at()),
                is_too_long,
            });
        }
        Ok(ContextSize {
            read: None,
            since: end,
            is_too_long,
        })
    }

    /// The conversation's last call of the model, a subagent's left out; none before the first one.
    pub fn last_call(&self) -> io::Result<Option<Call>> {
        let file = File::open(self.path())?;
        let end = file.metadata()?.len();
        let mut is_compacted = false;
        for answered in Backwards::<Answered>::before(file, end, &KINDS)? {
            let answered = answered?;
            if answered.is_sidechain {
                continue;
            }
            is_compacted |= answered.subtype.as_deref() == Some(COMPACTED);
            if let Some(tokens) = answered.read() {
                return Ok(Some(Call {
                    tokens,
                    at: answered.timestamp,
                    is_compacted,
                }));
            }
        }
        Ok(None)
    }
}
