//! The calls of `co memory propose`: how many notes come, and what is sent back.

use std::{
    fs,
    io,
    path::Path,
};

use co_core::{
    At,
    NoteId,
};
use co_sys::PlainFile as _;
use serde::Serialize;

/// The log's file in the memory folder.
const FILE: &str = "proposed.jsonl";

/// One call.
#[derive(Debug, Serialize)]
pub struct Call {
    /// When.
    pub at: At,
    /// The member.
    pub by: String,
    /// What came of it.
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// What came of a call.
#[derive(Debug, Serialize)]
#[serde(tag = "outcome", rename_all = "lowercase")]
pub enum Outcome {
    /// The member got the questions.
    Asked,
    /// These lines were wrong.
    Back {
        /// Their names.
        fields: Vec<&'static str>,
    },
    /// The member saw where its event would have come.
    Shown,
    /// The note waits for its reader.
    Kept {
        /// Its id.
        id: NoteId,
    },
}

impl Call {
    /// Adds the call to the log in `folder`.
    pub fn log(&self, folder: &Path) -> io::Result<()> {
        fs::create_dir_all(folder)?;
        folder.join(FILE).append_line(serde_json::to_vec(self)?)
    }
}
