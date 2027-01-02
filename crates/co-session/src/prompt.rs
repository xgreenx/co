//! The prompts and cut markers of a transcript: who sent each prompt, when, and the words a person typed.

use std::{
    fmt,
    fs::File,
    io,
    path::{
        Path,
        PathBuf,
    },
    sync::LazyLock,
    time::SystemTime,
};

use co_core::{
    pasted,
    pattern,
};
use jiff::Timestamp;
use memchr::memmem;
use regex::{
    Regex,
    bytes::Regex as BytesRegex,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    backwards::Backwards,
    content::Content,
    loose::JsonLine,
    summon::Summon,
    transcript::Transcript,
    turns::By,
};

/// The texts Claude Code writes as the one block of a turn that was interrupted, by the app or by a person.
const INTERRUPTED: [&str; 2] = [
    "[Request interrupted by user]",
    "[Request interrupted by user for tool use]",
];
/// The origins of prompts the company or the app sent, which no person typed.
const PASSED: [&str; 3] = ["peer", "plugin", "task-notification"];
/// The origin of a prompt a person typed.
const HUMAN: &str = "human";
/// How the words of an app's own command begin.
const COMMAND: &str = "<command-";

/// What Claude Code writes of a compaction, whole: the command as a person typed it, and the line that says it is done.
static COMPACTION: LazyLock<Regex> = pattern!(
    r"^(?:<command-name>/compact</command-name>\s*<command-message>compact</command-message>\s*<command-args>[^<]*</command-args>|<local-command-stdout>Compacted\b[^<]*</local-command-stdout>)$"
);
/// The app's notes inside a prompt: from the first opening tag to the last closing one, or to the end.
static REMINDER: LazyLock<Regex> =
    pattern!(r"(?s)<system-reminder>(?:.*</system-reminder>|.*)");
/// An entry's own id and time pair, as Claude Code writes them next to each other.
static OWN_TIMESTAMP: LazyLock<BytesRegex> =
    pattern!(bytes r#"(?-u)"uuid":"[0-9a-f-]{36}","timestamp":"([^"]+)""#);
/// A JSON text, or a bracket that opens or closes an object or a list.
static NESTING: LazyLock<BytesRegex> =
    pattern!(bytes r#"(?-u)"(?:[^"\\]|\\.)*"|[{}\[\]]"#);

/// A prompt that started a turn or was queued into one: its id, when it was sent, whether a person typed it, and then
/// its words, all its text outside the app's `<system-reminder>` blocks with white space folded; empty for an app's
/// command. One that is no person's is of an unknown origin.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prompted {
    /// The entry's id.
    pub uuid: String,
    /// When it was sent.
    pub at: SystemTime,
    /// Whether a person typed it.
    pub person: bool,
    /// What the person typed, folded; empty for any other prompt.
    pub words: String,
    /// The session's directory when the prompt was sent, as the transcript records it.
    pub cwd: String,
}

impl Prompted {
    /// Whether a person typed exactly `words`, the whole prompt, however its spaces fall.
    pub fn says(&self, words: &str) -> bool {
        self.person && self.words == Words(words).folded()
    }

    /// Whether the person wrote `words` in it, from a word's start to a word's end, however their spaces fall. What the
    /// app marks as pasted is not theirs.
    pub fn quotes(&self, words: &str) -> bool {
        let (own, words) = (self.own(), Words(words).folded());
        let ends = |at: usize| {
            let (before, after) = (&own[..at], &own[at + words.len()..]);
            !before.ends_with(char::is_alphanumeric)
                && !after.starts_with(char::is_alphanumeric)
        };
        self.person
            && !words.is_empty()
            && own.match_indices(&words).any(|(at, _)| ends(at))
    }

    /// Whether `words` are all that the person wrote in it, however their spaces fall.
    pub fn is_all(&self, words: &str) -> bool {
        self.person && self.own() == Words(words).folded()
    }

    /// The words the person wrote: all but the blocks the app marks as pasted.
    pub fn own(&self) -> String {
        Words(&pasted::without(&self.words)).folded()
    }
}

/// A main-thread turn that was interrupted: its marker's id and when. A turn the app cuts and one a person stops
/// leave the same marker.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cut {
    /// The marker's id.
    pub uuid: String,
    /// When the marker was written.
    pub at: SystemTime,
}

/// What a prompting line of a transcript is.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Said {
    /// A cut marker.
    Cut(Cut),
    /// A prompt.
    Prompted(Prompted),
}

/// Why a line that may be a marker or a prompt was not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Why {
    /// The line is no JSON.
    NoJson,
    /// The line is JSON, but lacks a field an entry has, or holds one of a shape an entry never has.
    NoEntry,
}

/// A line that may be a marker or a prompt and was not read: why, where it starts in its transcript, and its entry's
/// own time when it holds one. It holds none of the line's text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unparsed {
    /// Why it was not read.
    pub why: Why,
    /// Its transcript.
    pub path: PathBuf,
    /// The byte offset where the line starts.
    pub offset: u64,
    /// The time of the line's own entry, when its text holds one at the top level of its object.
    pub own: Option<SystemTime>,
    /// When it was written: its own time, else that of the nearest entry before it with a time of its own, and never
    /// before [`Transcript::since`]. Dated when it is read, so every reader of it reads the same date.
    pub at: SystemTime,
}

impl Unparsed {
    /// The time of a broken line's own entry: a uuid and time pair at the top level of its object, not one a nested
    /// object carries, nor one a line cut short before its own pair holds.
    fn own_time(line: &[u8]) -> Option<SystemTime> {
        let mut depth = 0i64;
        let mut read = 0;
        for found in OWN_TIMESTAMP.captures_iter(line) {
            let whole = found.get(0)?;
            for token in NESTING.find_iter(&line[read..whole.start()]) {
                match token.as_bytes() {
                    b"{" | b"[" => depth += 1,
                    b"}" | b"]" => depth -= 1,
                    _ => {}
                }
            }
            read = whole.start();
            let at = found
                .get(1)
                .and_then(|at| std::str::from_utf8(at.as_bytes()).ok())
                .and_then(Transcript::time);
            if depth == 1 && at.is_some() {
                return at;
            }
        }
        None
    }

    /// Dates a line without a time of its own by the nearest line before it that is an entry with one, read
    /// backwards from the line in `transcript`, its open file.
    pub(crate) fn date(&mut self, transcript: &File) -> io::Result<()> {
        if self.own.is_some() {
            return Ok(());
        }
        for dated in Backwards::<Dated>::before(
            transcript.try_clone()?,
            self.offset,
            &[br#""timestamp""#],
        )? {
            if let Some(at) = dated?.timestamp.as_deref().and_then(Transcript::time) {
                self.at = self.at.max(at);
                break;
            }
        }
        Ok(())
    }
}

/// A line's own time, which dates the unparsed line after it.
#[derive(Deserialize)]
pub(crate) struct Dated {
    pub(crate) timestamp: Option<String>,
}

impl fmt::Display for Unparsed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        match self.why {
            Why::NoJson => write!(f, "a line of {name} does not parse"),
            Why::NoEntry => write!(f, "a line of {name} is no entry"),
        }
    }
}

/// A transcript line read for a prompt: its `type` picks what is read, and a line of another type is not read further.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub(crate) enum Line {
    User(User),
    /// The model's answer, of which the same fields count.
    Assistant(User),
    Attachment(Attached),
    #[serde(other)]
    Other,
}

/// A user entry: a person's or a peer's prompt, a cut marker, or context the app added.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct User {
    uuid: Option<String>,
    timestamp: Option<String>,
    cwd: Option<String>,
    is_sidechain: Option<bool>,
    prompt_source: Option<String>,
    is_meta: Option<bool>,
    is_compact_summary: Option<bool>,
    origin: Option<Origin>,
    message: Option<Message>,
}

/// An attachment entry, a queued prompt among others.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Attached {
    uuid: Option<String>,
    timestamp: Option<String>,
    cwd: Option<String>,
    is_sidechain: Option<bool>,
    attachment: Option<Attachment>,
}

/// What an attachment holds: a prompt queued into a running turn, or something else.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Attachment {
    QueuedCommand(Queued),
    #[serde(other)]
    Other,
}

/// A prompt queued into a running turn.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Queued {
    prompt: Option<Content<Block>>,
    is_meta: Option<bool>,
    is_compact_summary: Option<bool>,
    origin: Option<Origin>,
}

#[derive(Deserialize)]
struct Message {
    content: Option<Content<Block>>,
}

/// Who or what sent a prompt.
#[derive(Deserialize)]
struct Origin {
    kind: Option<String>,
}

/// A block of a message's content: a text, or another kind.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Block {
    Text {
        text: String,
    },
    #[serde(rename = "tool_use")]
    Call,
    #[serde(other)]
    Other,
}

/// What of a member's work an entry begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Begins {
    /// A turn, or it was queued into one: no tool's result, and none of the context that the app adds.
    Prompt,
    /// So many calls of tools.
    Calls(usize),
    Nothing,
}

impl Content<Block> {
    /// How many calls of tools it holds.
    fn calls(&self) -> usize {
        match self {
            Self::Text(_) => 0,
            Self::Blocks(blocks) => {
                let calls = blocks.iter().filter(|block| matches!(block, Block::Call));
                calls.count()
            }
        }
    }

    /// Whether the content is one text block whose text is a cut marker.
    fn marks(&self) -> bool {
        match self {
            Self::Blocks(blocks) => match blocks.as_slice() {
                [Block::Text { text }] => {
                    INTERRUPTED.contains(&text.trim_matches(Words::spaced))
                }
                _ => false,
            },
            Self::Text(_) => false,
        }
    }

    /// Whether the content is the watcher's wake, whole: its ids are all that varies.
    fn summons(&self, co: &str) -> bool {
        let text = match self {
            Self::Text(text) => text,
            Self::Blocks(blocks) => match blocks.as_slice() {
                [Block::Text { text }] => text,
                _ => return false,
            },
        };
        Summon::is(text, co)
    }

    /// Whether the content is what Claude Code writes of a compaction, and nothing beside it.
    fn compacts(&self) -> bool {
        matches!(self, Self::Text(text) if COMPACTION.is_match(text.trim()))
    }

    /// The words of the text blocks: their text outside the app's notes, folded.
    fn words(&self) -> String {
        Words(&self.text()).folded()
    }

    /// The text blocks as written, without the app's notes.
    fn text(&self) -> String {
        match self {
            Self::Text(text) => REMINDER.replace_all(text, "").into_owned(),
            Self::Blocks(blocks) => blocks
                .iter()
                .filter_map(|block| match block {
                    Block::Text { text } => {
                        Some(REMINDER.replace_all(text, "").into_owned())
                    }
                    Block::Call | Block::Other => None,
                })
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }
}

/// The prompt fields of a user entry or a queued command, with its entry's id, time and directory.
struct Asked<'a> {
    /// Whether it is a user entry's own prompt, which may be a marker, rather than a queued one.
    own: bool,
    uuid: Option<&'a str>,
    timestamp: Option<&'a str>,
    cwd: Option<&'a str>,
    prompt_source: bool,
    meta: bool,
    compact: bool,
    origin: Option<&'a str>,
    content: Option<&'a Content<Block>>,
}

impl Line {
    /// The prompt fields of a main-thread user entry or queued command; none for any other line.
    fn asked(&self) -> Option<Asked<'_>> {
        match self {
            Self::User(user) if user.is_sidechain != Some(true) => Some(Asked {
                own: true,
                uuid: user.uuid.as_deref(),
                timestamp: user.timestamp.as_deref(),
                cwd: user.cwd.as_deref(),
                prompt_source: user.prompt_source.is_some(),
                meta: user.is_meta == Some(true),
                compact: user.is_compact_summary == Some(true),
                origin: user
                    .origin
                    .as_ref()
                    .and_then(|origin| origin.kind.as_deref()),
                content: user
                    .message
                    .as_ref()
                    .and_then(|message| message.content.as_ref()),
            }),
            Self::Attachment(Attached {
                uuid,
                timestamp,
                cwd,
                is_sidechain,
                attachment: Some(Attachment::QueuedCommand(queued)),
            }) if *is_sidechain != Some(true) => Some(Asked {
                own: false,
                uuid: uuid.as_deref(),
                timestamp: timestamp.as_deref(),
                cwd: cwd.as_deref(),
                prompt_source: false,
                meta: queued.is_meta == Some(true),
                compact: queued.is_compact_summary == Some(true),
                origin: queued
                    .origin
                    .as_ref()
                    .and_then(|origin| origin.kind.as_deref()),
                content: queued.prompt.as_ref(),
            }),
            _ => None,
        }
    }

    /// The entry's id and time, and what of a member's work it begins in the main conversation.
    pub(crate) fn begins(&self) -> Option<(&str, Timestamp, Begins)> {
        if let Self::Assistant(answer) = self {
            let calls = answer.message.as_ref().and_then(|one| one.content.as_ref());
            let calls = match answer.is_sidechain {
                Some(true) => 0,
                _ => calls.map_or(0, Content::calls),
            };
            let at = answer.timestamp.as_deref()?.parse().ok()?;
            return Some((answer.uuid.as_deref()?, at, Begins::Calls(calls)));
        }
        let asked = self.asked()?;
        let says = |content: &Content<Block>| !content.text().trim().is_empty();
        let prompts = !asked.meta && !asked.compact && asked.content.is_some_and(says);
        Some((
            asked.uuid?,
            asked.timestamp?.parse().ok()?,
            if prompts {
                Begins::Prompt
            } else {
                Begins::Nothing
            },
        ))
    }

    /// What a person or the model says in the main conversation, with the entry's id and time; none for any other line.
    pub(crate) fn spoken(&self) -> Option<(String, Timestamp, By, String)> {
        let of = |uuid: &str, at: &str, by, content: &Content<Block>| {
            let text = content.text();
            (!text.trim().is_empty()).then_some((
                uuid.to_owned(),
                at.parse().ok()?,
                by,
                text,
            ))
        };
        if let Self::Assistant(answer) = self {
            let content = answer.message.as_ref()?.content.as_ref()?;
            let main = answer.is_sidechain != Some(true) && answer.is_meta != Some(true);
            return main
                .then(|| {
                    of(
                        answer.uuid.as_deref()?,
                        answer.timestamp.as_deref()?,
                        By::Model,
                        content,
                    )
                })
                .flatten();
        }
        let asked = self.asked()?;
        // Whatever the watcher's wake says, no person typed it, so its command's path does not matter here.
        match asked.said("") {
            Ok(Some(Said::Prompted(prompt)))
                if prompt.person && !prompt.words.is_empty() =>
            {
                of(asked.uuid?, asked.timestamp?, By::Person, asked.content?)
            }
            _ => None,
        }
    }
}

impl Asked<'_> {
    /// The marker or the prompt the fields are; none for the app's context, the company's and the app's own prompts, the
    /// watcher's wake and the lines of a compaction. A marker or a prompt without its id or time is no entry.
    fn said(&self, co: &str) -> Result<Option<Said>, Why> {
        if self.meta
            || self.compact
            || self.origin.is_some_and(|kind| PASSED.contains(&kind))
        {
            return Ok(None);
        }
        let person = self.origin == Some(HUMAN);
        if !person && self.content.is_some_and(|content| content.summons(co)) {
            return Ok(None);
        }
        let is_bare = self.own && self.origin.is_none() && !self.prompt_source;
        if is_bare && self.content.is_some_and(Content::compacts) {
            return Ok(None);
        }
        let at = self
            .timestamp
            .and_then(Transcript::time)
            .ok_or(Why::NoEntry)?;
        let uuid = self.uuid.ok_or(Why::NoEntry)?.to_owned();
        if is_bare && self.content.is_some_and(Content::marks) {
            return Ok(Some(Said::Cut(Cut { uuid, at })));
        }
        let words = match self.content {
            Some(content) if person => content.words(),
            _ => String::new(),
        };
        Ok(Some(Said::Prompted(Prompted {
            uuid,
            at,
            person,
            words: if words.starts_with(COMMAND) {
                String::new()
            } else {
                words
            },
            cwd: self.cwd.unwrap_or_default().to_owned(),
        })))
    }
}

impl Said {
    /// What a transcript line that may prompt is; `Unparsed` for one that is no JSON, a user or attachment entry of a
    /// shape Claude Code does not write, or a marker or prompt without its id or time.
    pub(crate) fn of(
        line: &[u8],
        co: &str,
        path: &Path,
        offset: u64,
    ) -> Result<Option<Self>, Unparsed> {
        let unparsed = |why| {
            let own = Unparsed::own_time(line);
            Unparsed {
                why,
                path: path.to_owned(),
                offset,
                own,
                at: own.unwrap_or_else(Transcript::since),
            }
        };
        let read = match JsonLine(line).parse::<Line>() {
            Ok(read) => read,
            Err(error) if error.is_data() => return Err(unparsed(Why::NoEntry)),
            Err(_) => return Err(unparsed(Why::NoJson)),
        };
        match read.asked() {
            Some(asked) => asked.said(co).map_err(unparsed),
            None => Ok(None),
        }
    }

    /// The entry's id.
    pub(crate) fn uuid(&self) -> &str {
        match self {
            Self::Cut(cut) => &cut.uuid,
            Self::Prompted(prompted) => &prompted.uuid,
        }
    }

    /// Whether a line may be a marker or a prompt: a user entry that holds no tool's result, or a queued command.
    pub(crate) fn may_be(line: &[u8]) -> bool {
        let holds = |text: &[u8]| memmem::find(line, text).is_some();
        holds(br#""type":"user""#) && !holds(br#""tool_result""#)
            || holds(br#""queued_command""#)
    }
}

/// A prompt's text read as words, split at white space.
struct Words<'a>(&'a str);

impl Words<'_> {
    /// Whether a character parts two words: Unicode's white space, and the four separators below a space.
    fn spaced(c: char) -> bool {
        c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
    }

    /// The words, one space between two.
    fn folded(self) -> String {
        self.0
            .split(Self::spaced)
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
}
