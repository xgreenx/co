//! Which notes members were shown, when and beside which call.

use co_core::IfThere;
use std::io;
use std::path::Path;

use co_core::{At, NoteId, ToolUseId};
use serde::{Deserialize, Serialize};

/// One showing of a note, a line of the log at [`co_core::Home::notes_shown`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Showing {
    /// When.
    pub at: At,
    /// The note.
    pub note: NoteId,
    /// The member it was shown to.
    pub member: String,
    /// The Claude conversation.
    pub conversation: String,
    /// The tool call it was shown beside; none beside a prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<ToolUseId>,
}

/// The showings a log holds, in the order they were written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Showings {
    /// Each showing.
    pub shown: Vec<Showing>,
    /// How many lines read as none.
    pub unread: usize,
}

impl Showings {
    /// The showings of the log at `path`; none where no note was shown yet, so that the file is missing.
    pub fn at(path: &Path) -> io::Result<Showings> {
        let log = std::fs::read(path).if_there()?;
        Ok(log.map_or_else(Showings::default, |log| Showings::from(log.as_slice())))
    }
}

impl From<&[u8]> for Showings {
    fn from(log: &[u8]) -> Showings {
        let mut showings = Showings::default();
        for line in log.split(|byte| *byte == b'\n').filter(|line| !line.is_empty()) {
            match serde_json::from_slice(line) {
                Ok(showing) => showings.shown.push(showing),
                Err(_) => showings.unread += 1,
            }
        }
        showings
    }
}
