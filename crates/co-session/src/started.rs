//! What a conversation was started with, by its transcript: the system prompt and the files of instructions.

use std::{
    collections::BTreeMap,
    fs::File,
    io,
};

use serde::Deserialize;

use crate::{
    backwards::Backwards,
    transcript::Transcript,
};

/// What a line holds that tells of the start, or of the compaction behind which it is told anew. A text that quotes one has its
/// quotes escaped.
const KINDS: [&[u8]; 3] = [
    br#""type":"prompt_snapshot""#,
    br#""type":"instructions""#,
    br#""subtype":"compact_boundary""#,
];

#[derive(Deserialize)]
struct Entry {
    subtype: Option<String>,
    attachment: Option<Attachment>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Attachment {
    PromptSnapshot {
        #[serde(rename = "systemPrompt")]
        system_prompt: Vec<String>,
    },
    Instructions {
        files: Vec<Instructions>,
        /// The paths of those that are gone since the line before.
        #[serde(default)]
        removed: Vec<String>,
        /// Whether `files` are only those that are new or changed since the line before.
        #[serde(default)]
        changed: bool,
    },
    #[serde(other)]
    Other,
}

/// A file of instructions.
#[derive(Deserialize)]
struct Instructions {
    path: String,
    content: String,
}

impl Transcript {
    /// The texts that its conversation was started with and has in view at the transcript's end: the blocks of the system prompt, then
    /// the files of instructions by their paths, each as it was told last. Claude Code writes both down anew behind a compaction, so
    /// nothing before the last one is read. Empty where it tells of neither.
    pub fn started_with(&self) -> io::Result<Vec<String>> {
        let file = File::open(self.path())?;
        let end = file.metadata()?.len();
        let mut prompt = None;
        // None for a file that is gone.
        let mut files: BTreeMap<String, Option<String>> = BTreeMap::new();
        let mut is_whole = false;
        for entry in Backwards::<Entry>::before(file, end, &KINDS)? {
            let Entry {
                subtype,
                attachment,
            } = entry?;
            if subtype.as_deref() == Some("compact_boundary") {
                break;
            }
            match attachment {
                Some(Attachment::PromptSnapshot { system_prompt }) => {
                    prompt.get_or_insert(system_prompt);
                }
                Some(Attachment::Instructions {
                    files: told,
                    removed,
                    changed,
                }) if !is_whole => {
                    for Instructions { path, content } in told {
                        files.entry(path).or_insert(Some(content));
                    }
                    for path in removed {
                        files.entry(path).or_insert(None);
                    }
                    is_whole = !changed;
                }
                Some(Attachment::Instructions { .. } | Attachment::Other) | None => {}
            }
            if prompt.is_some() && is_whole {
                break;
            }
        }
        let files = files.into_values().flatten();
        Ok(prompt.into_iter().flatten().chain(files).collect())
    }
}
