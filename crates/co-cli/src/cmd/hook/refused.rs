//! What a conversation's transcript gained since its last hook: the calls a permission rule of the settings refused, and
//! the ends of commands in the background. Claude Code runs no hook after either, so the next hook reads them there.

use std::fs::{self, File};
use std::io::{self, BufRead as _, BufReader, Seek as _, SeekFrom};
use std::path::PathBuf;

use co_core::IfThere as _;
use serde::Deserialize;
use serde::de::IgnoredAny;

use crate::cmd::hook::call::ToolCall;
use crate::cmd::hook::longrun::Ended;
use crate::cmd::hook::post::Kept;

/// How the answer of a refused call opens; its command follows.
const OPENING: &str = "Permission to use ";
/// How it goes on after the command.
const END: &str = " has been denied.";
/// How the answer ends when a rule forbids a path the call reads or writes: `sed to '/a/b' was blocked by a deny rule.`
const BLOCKED: &str = " was blocked by a deny rule.";

/// What a transcript gained.
#[derive(Default)]
pub struct Gained {
    /// The refused calls, oldest first, each with its answer as its error.
    pub(crate) refused: Vec<ToolCall>,
    /// The ends of commands in the background, oldest first.
    pub(crate) ended: Vec<Ended>,
}

/// A conversation's transcript and the file that holds how far the hooks read it.
pub struct Recorded {
    /// The transcript, which Claude Code appends to.
    transcript: PathBuf,
    /// The file with the length read, in bytes.
    read: PathBuf,
}

impl Recorded {
    /// Those of `transcript`, read as far as the file `read` says.
    pub fn of(transcript: PathBuf, read: PathBuf) -> Recorded {
        Recorded { transcript, read }
    }

    /// What it gained since the last read. The first read finds
    /// nothing and keeps the transcript's length, and so does one of a transcript that is
    /// shorter than what was read. A new
    /// conversation's first prompt comes before its transcript: nothing is read of it yet.
    pub fn take(&self) -> io::Result<Gained> {
        let Some(mut file) = File::open(&self.transcript).if_there()? else {
            Kept(&self.read).replace(b"0")?;
            return Ok(Gained::default());
        };
        let length = file.metadata()?.len();
        let Some(from) = self.from()?.filter(|from| *from <= length) else {
            Kept(&self.read).replace(length.to_string().as_bytes())?;
            return Ok(Gained::default());
        };
        file.seek(SeekFrom::Start(from))?;
        let (mut reader, mut line, mut end) = (BufReader::new(file), Vec::new(), from);
        let mut gained = Gained::default();
        // The last line may be half written; the next read takes it whole.
        while reader.read_until(b'\n', &mut line)? > 0 && line.ends_with(b"\n") {
            end += u64::try_from(line.len()).map_err(io::Error::other)?;
            if let Ok(text) = str::from_utf8(&line) {
                if text.contains(OPENING) || text.contains(BLOCKED) {
                    gained.refused.extend(Entry::refused(&line));
                }
                gained.ended.extend(Ended::of(text));
            }
            line.clear();
        }
        if end != from {
            Kept(&self.read).replace(end.to_string().as_bytes())?;
        }
        Ok(gained)
    }

    /// The length read last; none before the first read, and none, logged, for a file that holds no length.
    fn from(&self) -> io::Result<Option<u64>> {
        let Some(kept) = fs::read_to_string(&self.read).if_there()? else {
            return Ok(None);
        };
        let length = kept.parse().inspect_err(
            |error| tracing::warn!(%error, path = %self.read.display(), "co hook: how far the transcript was read is lost"),
        );
        Ok(length.ok())
    }
}

/// A transcript's line, the fields that hold a refused call's answer.
#[derive(Deserialize)]
struct Entry {
    message: Message,
}

/// What a line's speaker said.
#[derive(Deserialize)]
struct Message {
    content: Vec<Block>,
}

/// A part of what was said.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    /// What a tool call answered.
    ToolResult {
        /// The answer; a refusal's is plain text.
        #[serde(default)]
        content: Option<Answer>,
        /// Whether the call failed.
        #[serde(default)]
        is_error: bool,
    },
    /// Anything else.
    #[serde(other)]
    Other,
}

/// A tool's answer.
#[derive(Deserialize)]
#[serde(untagged)]
enum Answer {
    /// Plain text.
    Text(String),
    /// Blocks, such as an image's.
    Other(IgnoredAny),
}

impl Entry {
    /// The refused calls whose answers `line` holds; none for a line that quotes one.
    fn refused(line: &[u8]) -> Vec<ToolCall> {
        let Ok(entry) = serde_json::from_slice::<Entry>(line) else {
            return Vec::new();
        };
        let answers = entry.message.content.into_iter().filter_map(|block| match block {
            Block::ToolResult {
                content: Some(Answer::Text(text)),
                is_error: true,
            } => Some(text),
            _ => None,
        });
        answers
            .filter(|text| is_refusal(text))
            .map(|text| ToolCall {
                error: Some(text),
                ..ToolCall::default()
            })
            .collect()
    }
}

/// Whether a failed call's answer is a refusal. A command that ran and failed may print one: its answer opens with a
/// line of its exit code.
fn is_refusal(text: &str) -> bool {
    let denied = text.starts_with(OPENING) && text.contains(END);
    denied || (text.ends_with(BLOCKED) && !text.contains('\n'))
}
