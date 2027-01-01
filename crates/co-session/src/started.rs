//! What a conversation was started with, by its transcript: the system prompt and the files of instructions.

use std::{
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
    },
    #[serde(other)]
    Other,
}

/// A file of instructions.
#[derive(Deserialize)]
struct Instructions {
    content: String,
}

impl Transcript {
    /// The texts that its conversation was started with and has in view at its first `length` bytes: the blocks of the system prompt,
    /// then the files of instructions. Claude Code writes both down anew behind a compaction, so nothing before the last one is read.
    /// Empty where it tells of neither.
    pub fn started_with(&self, length: u64) -> io::Result<Vec<String>> {
        let (mut prompt, mut files) = (None, None);
        for entry in Backwards::<Entry>::before(File::open(self.path())?, length, &KINDS)?
        {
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
                Some(Attachment::Instructions { files: read }) => {
                    files.get_or_insert(read);
                }
                Some(Attachment::Other) | None => {}
            }
            if prompt.is_some() && files.is_some() {
                break;
            }
        }
        let files = files.into_iter().flatten().map(|file| file.content);
        Ok(prompt.into_iter().flatten().chain(files).collect())
    }
}
