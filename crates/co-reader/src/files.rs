//! The files that somebody sent with a question or a task: what is read of them, what is left out and why.

use std::{
    borrow::Cow,
    fmt,
    iter,
    str,
    sync::LazyLock,
};

use base64::{
    DecodeError,
    Engine as _,
    prelude::BASE64_STANDARD,
};
use co_core::{
    Approvals,
    attached::{
        FileKind,
        FileName,
    },
    pattern,
};
use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    picture::Dimensions,
    session::{
        Block,
        input,
    },
};

/// The most bytes that a session is given of the texts of one message, together. As many cost about a fifth of a dollar
/// with a large model, and an answer has to be paid besides.
const TEXTS: usize = 40 * 1024;
/// What a PDF with a password names in its trailer.
const LOCK: &[u8] = b"/Encrypt";
/// A code that sets a colour, moves the cursor or clears a line of a terminal.
static CODES: LazyLock<Regex> = pattern!(r"\x1b\[[0-9;?]*[A-Za-z]");

/// How many files, and how many bytes of them, are still read for one message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Allowance {
    files: usize,
    bytes: u64,
}

impl Default for Allowance {
    /// All that one message has. In base64 it stays below ten million letters.
    fn default() -> Allowance {
        Allowance {
            files: 4,
            bytes: 7 * 1024 * 1024,
        }
    }
}

impl Allowance {
    /// Takes a file of `size` bytes out of it, or says why that is not read.
    pub fn take(&mut self, size: u64) -> Result<(), LeftOut> {
        let files = self.files.checked_sub(1).ok_or(LeftOut::Many)?;
        let bytes = self.bytes.checked_sub(size).ok_or(LeftOut::Large)?;
        *self = Allowance { files, bytes };
        Ok(())
    }
}

/// A file's bytes, in base64 wherever they travel.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct FileBytes(Vec<u8>);

impl From<Vec<u8>> for FileBytes {
    fn from(bytes: Vec<u8>) -> FileBytes {
        FileBytes(bytes)
    }
}

impl TryFrom<String> for FileBytes {
    type Error = DecodeError;

    fn try_from(text: String) -> Result<FileBytes, DecodeError> {
        BASE64_STANDARD.decode(text).map(FileBytes)
    }
}

impl From<FileBytes> for String {
    fn from(bytes: FileBytes) -> String {
        BASE64_STANDARD.encode(bytes.0)
    }
}

impl FileBytes {
    /// They without the codes that colour a text in a terminal, where they are such a text: a build's log is full of them,
    /// and one inside a credential would hide it.
    fn uncoloured(self) -> FileBytes {
        let plain = match str::from_utf8(&self.0) {
            Ok(text) if FileKind::begun(&self.0).is_none() => CODES.replace_all(text, ""),
            _ => return self,
        };
        match FileKind::is_plain(&plain) {
            true => FileBytes(plain.into_owned().into_bytes()),
            false => self,
        }
    }

    /// The text they are, with `room` bytes of it at most: its beginning and, for the most part, its end, where a log
    /// says what went wrong.
    fn within(&self, room: usize) -> Cow<'_, str> {
        let Some(left) = self.0.len().checked_sub(room).filter(|&left| left > 0) else {
            return String::from_utf8_lossy(&self.0);
        };
        let first = room / 4;
        // Each cut may stand inside a character.
        let cut = char::REPLACEMENT_CHARACTER;
        let begin = String::from_utf8_lossy(&self.0[..first]);
        let end = String::from_utf8_lossy(&self.0[first + left..]);
        let (begin, end) = (begin.trim_end_matches(cut), end.trim_start_matches(cut));
        Cow::Owned(format!("{begin}\n[{left} bytes are left out here]\n{end}"))
    }
}

impl AsRef<[u8]> for FileBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for FileBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FileBytes({})", self.0.len())
    }
}

/// Why a file is not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftOut {
    /// It is of another kind, or broken.
    Kind,
    /// It has too many bytes or pixels.
    Large,
    /// Enough others are read.
    Many,
    /// Slack did not hand it over whole.
    Unloaded,
    /// It opens with a password alone.
    Locked,
    /// It holds what looks like a credential.
    Credential,
    /// Nobody could say whether it shows a credential.
    Unchecked,
}

impl fmt::Display for LeftOut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            LeftOut::Kind => "it is no picture, PDF or plain text",
            LeftOut::Large => "it is too large",
            LeftOut::Many => "four are read at most",
            LeftOut::Unloaded => "it did not load",
            LeftOut::Locked => "it has a password",
            LeftOut::Credential => "it seems to show a credential",
            LeftOut::Unchecked => "it could not be checked for a credential",
        })
    }
}

/// What there is of a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileContent {
    /// Its bytes: a picture, a PDF or a text.
    Read(FileBytes),
    /// It is not read.
    Left(LeftOut),
}

impl FileContent {
    /// The file of `bytes`, where a session may read it, a text without its colours. A text with a credential, by the patterns of `approvals`, stays
    /// out as a whole.
    pub fn of(bytes: FileBytes, approvals: &Approvals) -> FileContent {
        let bytes = bytes.uncoloured();
        let kind = FileKind::of(&bytes.0);
        let why = match kind {
            FileKind::Other => Some(LeftOut::Kind),
            FileKind::Png | FileKind::Jpeg | FileKind::Webp | FileKind::Gif => {
                match Dimensions::of(kind, &bytes.0) {
                    None => Some(LeftOut::Kind),
                    Some(sides) => (!sides.fit()).then_some(LeftOut::Large),
                }
            }
            FileKind::Pdf => {
                let mut places = bytes.0.windows(LOCK.len());
                places.any(|place| place == LOCK).then_some(LeftOut::Locked)
            }
            FileKind::Text => {
                let text = String::from_utf8_lossy(&bytes.0);
                approvals.split_secret(&text).map(|_| LeftOut::Credential)
            }
        };
        why.map_or(FileContent::Read(bytes), FileContent::Left)
    }
}

/// A file that came with a message, or before it in its thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GivenFile {
    /// Its number among those of the message, from 1. Everybody who hears of the file hears this one.
    pub number: u32,
    /// Its name.
    pub name: FileName,
    /// Whether it came with something said before the message.
    pub earlier: bool,
    /// What there is of it.
    pub content: FileContent,
}

impl GivenFile {
    /// What it is; none where it is not read.
    pub fn kind(&self) -> Option<FileKind> {
        self.bytes().map(|bytes| FileKind::of(&bytes.0))
    }

    /// Its bytes; none where it is not read.
    pub fn bytes(&self) -> Option<&FileBytes> {
        match &self.content {
            FileContent::Read(bytes) => Some(bytes),
            FileContent::Left(_) => None,
        }
    }

    /// Whether only somebody who looks at it can say if it shows a credential.
    pub fn has_to_be_looked_at(&self) -> bool {
        self.kind().is_some_and(|kind| kind != FileKind::Text)
    }

    /// How many bytes of each text among `files` a session is given.
    pub(crate) fn room(files: &[GivenFile]) -> usize {
        let is_text = |file: &&GivenFile| file.kind() == Some(FileKind::Text);
        TEXTS / files.iter().filter(is_text).count().max(1)
    }

    /// It as a session is given it, a text with `room` bytes at most; none where it is not read.
    pub(crate) fn block(
        &self,
        room: usize,
    ) -> Option<Result<Block<'_>, serde_json::Error>> {
        /// A text, with the number that parts it from what somebody wrote in the chat.
        #[derive(Serialize)]
        struct Text<'t> {
            file: u32,
            text: Cow<'t, str>,
        }
        let bytes = self.bytes()?;
        Some(match self.kind()? {
            FileKind::Text => input(&Text {
                file: self.number,
                text: bytes.within(room),
            })
            .map(Block::text),
            kind => Ok(Block::of(kind, bytes)),
        })
    }

    /// It in the list that a session is given, which has `room` for a text.
    pub(crate) fn listed(&self, room: usize) -> Listed<'_> {
        let is_cut = self
            .bytes()
            .is_some_and(|bytes| bytes.0.len() > room && !self.has_to_be_looked_at());
        Listed {
            file: self.number,
            name: &self.name,
            came_with: match self.earlier {
                true => "the thread",
                false => "the question",
            },
            state: match (&self.content, self.kind()) {
                (FileContent::Left(why), _) => format!("not read: {why}"),
                (FileContent::Read(_), Some(kind)) if is_cut => {
                    format!("{kind}, of which you have the beginning and the end alone")
                }
                (FileContent::Read(_), kind) => {
                    kind.unwrap_or(FileKind::Other).to_string()
                }
            },
        }
    }
}

/// A file as a session reads of it.
#[derive(Serialize)]
pub(crate) struct Listed<'f> {
    file: u32,
    name: &'f FileName,
    came_with: &'static str,
    /// What it is, or why it is not read.
    state: String,
}

/// What whoever sent files is told of them, in the program's own words: it names none of them, as a name is their sender's
/// text and a chat may make a link of it.
#[derive(Clone, Copy, Debug)]
pub struct FilesTold<'f>(pub &'f [GivenFile]);

impl FilesTold<'_> {
    /// What stands below each word on files that were read.
    const WARNING: &'static str = "Don't send keys or passwords, also not in a picture.";
}

impl fmt::Display for FilesTold<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let place = |file: &GivenFile| match file.earlier {
            true => ", from before in this thread",
            false => "",
        };
        let read = self.0.iter().filter_map(|file| {
            let kind = file.kind()?;
            Some(format!(
                "I read file {}, {kind}{}.",
                file.number,
                place(file)
            ))
        });
        let left = self.0.iter().filter_map(|file| {
            let (FileContent::Left(why), number) = (&file.content, file.number) else {
                return None;
            };
            Some(match why {
                LeftOut::Credential => format!(
                    "File {number}{} seems to show a credential, so I left it out. Please change that credential, and send \
                     the file again without it.",
                    place(file)
                ),
                why => format!("I left out file {number}{}: {why}.", place(file)),
            })
        });
        let told: Vec<String> = read
            .chain(left)
            .chain(iter::once(FilesTold::WARNING.to_owned()))
            .collect();
        f.write_str(&told.join(" "))
    }
}
