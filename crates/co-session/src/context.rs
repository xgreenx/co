//! How much of its context a conversation holds, by its transcript's last call of the model.

use std::{
    fs::File,
    io,
};

use serde::Deserialize;

use crate::{
    backwards::Backwards,
    transcript::Transcript,
};

/// An answer of the model.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answered {
    /// Whether a subagent's: it has a context of its own.
    #[serde(default)]
    is_sidechain: bool,
    message: Message,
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

impl Transcript {
    /// The tokens that the model read in the conversation's last call; none before the first one.
    pub fn context(&self) -> io::Result<Option<u64>> {
        let file = File::open(self.path())?;
        let end = file.metadata()?.len();
        for answered in Backwards::<Answered>::before(file, end, &[br#""usage""#])? {
            let Answered {
                is_sidechain,
                message,
            } = answered?;
            if !is_sidechain {
                let Usage {
                    input_tokens,
                    cache_read_input_tokens,
                    cache_creation_input_tokens,
                } = message.usage;
                let read = input_tokens.saturating_add(cache_read_input_tokens);
                return Ok(Some(read.saturating_add(cache_creation_input_tokens)));
            }
        }
        Ok(None)
    }
}
