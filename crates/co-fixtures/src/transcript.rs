//! The lines Claude Code writes in a conversation's transcript.

use std::fmt;

use jiff::Timestamp;
use serde::Serialize;

/// The mark Claude Code writes when a person stops a turn; it displays as its line, without the newline.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase", tag = "type", rename = "user")]
pub struct StopMark {
    uuid: &'static str,
    timestamp: String,
    is_sidechain: bool,
    message: Message,
}

#[derive(Clone, Debug, Serialize)]
struct Message {
    content: [Block; 1],
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename = "text")]
struct Block {
    text: &'static str,
}

impl StopMark {
    /// The mark of a stop at `at`.
    pub fn at(at: Timestamp) -> StopMark {
        StopMark {
            uuid: "0b1c2d3e-4f50-4617-8293-a4b5c6d7e8f9",
            timestamp: at.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(),
            is_sidechain: false,
            message: Message {
                content: [Block {
                    text: "[Request interrupted by user]",
                }],
            },
        }
    }
}

impl fmt::Display for StopMark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&serde_json::to_string(self).map_err(|_| fmt::Error)?)
    }
}
