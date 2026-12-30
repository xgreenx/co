//! What a conversation reads of a long output. The settings may show more of one than [`Printed::LEAST`], for the review that
//! `co pr take` prints: of any other output past that, its two ends stand there and the path of a file that holds all.

use std::{
    collections::BTreeMap,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::ToolUseId;
use co_review::reading::Printed;
use serde::{
    Deserialize,
    Serialize,
};
use serde_json::Value;

use crate::cmd::hook::{
    call::ToolInput,
    post::{
        Event,
        Kept,
    },
};

/// The characters that stay at each end of an output that is cut.
const END: usize = 2_000;
/// What joins a command to another, or sends its output elsewhere.
const JOINS: &str = ";|&<>()`\n";
/// The programs of co that print a review.
const PROGRAMS: [&str; 2] = ["co", "co-current"];

/// What a command answered. Whoever replaces it gives each field back, also one that a later Claude Code adds: it takes
/// no answer of another shape.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Answered {
    /// What it printed.
    stdout: String,
    #[serde(flatten)]
    others: BTreeMap<String, Value>,
}

/// Claude Code's PostToolUse input, the fields that a long output needs.
#[derive(Deserialize)]
struct LongInput {
    #[serde(default)]
    hook_event_name: Event,
    tool_name: String,
    #[serde(default)]
    tool_input: ToolInput,
    tool_use_id: ToolUseId,
    tool_response: Answered,
    transcript_path: PathBuf,
}

impl LongInput {
    /// The file for the whole output, beside those that Claude Code writes itself, which go with the transcript; none for
    /// an id that names no file.
    fn file(&self) -> Option<PathBuf> {
        let ToolUseId(id) = &self.tool_use_id;
        let names = !id.is_empty()
            && id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte));
        let folder = self.transcript_path.with_extension("").join("tool-results");
        names.then(|| folder.join(format!("{id}.txt")))
    }

    /// Whether the command line is one call of `co pr take` and nothing else, so that all it printed is a review.
    fn takes_a_review(&self) -> bool {
        let line = self.tool_input.command.as_deref().unwrap_or_default();
        let line = line.trim();
        let mut words = line.split_whitespace();
        let program = words.next().and_then(|word| word.rsplit('/').next());
        !line.contains(|one| JOINS.contains(one))
            && program.is_some_and(|program| PROGRAMS.contains(&program))
            && words.next() == Some("pr")
            && words.next() == Some("take")
    }
}

/// A long output that was cut.
#[derive(Debug)]
pub(crate) struct Long {
    /// The answer that the conversation reads.
    pub(crate) answered: Answered,
    /// The file that holds the whole output.
    pub(crate) file: PathBuf,
}

impl Long {
    /// The long output of the command that the hook's input `text` tells of, once its file holds it; none for a short one,
    /// for a review, for one that Claude Code wrote to a file, and where nothing is written.
    pub(crate) fn of(text: &str) -> Option<Long> {
        if text.len() <= Printed::LEAST {
            return None;
        }
        let mut input: LongInput = serde_json::from_str(text).ok()?;
        let is_told = input
            .tool_response
            .others
            .contains_key("persistedOutputPath");
        if input.tool_name != "Bash"
            || input.hook_event_name != Event::PostToolUse
            || is_told
            || input.takes_a_review()
        {
            return None;
        }
        let file = input.file()?;
        let output = &input.tool_response.stdout;
        let cut = Long::cut(output, &file)?;
        let written = Kept(&file).replace(output.as_bytes());
        written
            .inspect_err(|error| {
                tracing::warn!(file = %file.display(), %error, "co hook post: a long output has no file, so it stands whole");
            })
            .ok()?;
        input.tool_response.stdout = cut;
        Some(Long {
            answered: input.tool_response,
            file,
        })
    }

    /// The two ends of `output` around the path of its `file`; none where it is short.
    fn cut(output: &str, file: &Path) -> Option<String> {
        let characters = output.chars().count();
        if characters <= Printed::LEAST {
            return None;
        }
        let (begins, _) = output.char_indices().nth(END)?;
        let (ends, _) = output.char_indices().nth(characters - END)?;
        Some(format!(
            "{}\n[… {} more characters; all of the output: {}]\n{}",
            &output[..begins],
            characters - 2 * END,
            file.display(),
            &output[ends..]
        ))
    }
}
