//! The files that somebody sent with a question or a task: what is read of them, what is left out and why.

use std::{
    borrow::Cow,
    fmt,
    iter,
    ops,
    str,
};

use base64::{
    DecodeError,
    Engine as _,
    prelude::BASE64_STANDARD,
};
use co_core::{
    Approvals,
    AsSeen as _,
    attached::{
        FileKind,
        FileName,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    pages::Pages,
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

/// How many files, how many bytes of them and how many pages of its PDFs are still read for one message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Allowance {
    files: usize,
    bytes: u64,
    pages: usize,
}

impl Allowance {
    /// The most bytes of files that are read for one message.
    const BYTES: usize = 7 * 1024 * 1024;
    /// The most pages of PDFs. As many cost about a quarter of a dollar with a large model, which reads each as a picture and
    /// as its text; a session's own limit is looked at only once it has read them all.
    const PAGES: usize = 30;
    /// The letters that as many bytes are in base64, as [`FileBytes`] travel.
    pub const LETTERS: usize = Allowance::BYTES.div_ceil(3) * 4;
}

impl Default for Allowance {
    /// All that one message has.
    fn default() -> Allowance {
        Allowance {
            files: 4,
            bytes: Allowance::BYTES as u64,
            pages: Allowance::PAGES,
        }
    }
}

impl Allowance {
    /// Takes a file of `size` bytes out of it, or says why that is not read.
    pub fn take(&mut self, size: u64) -> Result<(), LeftOut> {
        let files = self.files.checked_sub(1).ok_or(LeftOut::Many)?;
        let bytes = self.bytes.checked_sub(size).ok_or(LeftOut::Large)?;
        *self = Allowance {
            files,
            bytes,
            ..*self
        };
        Ok(())
    }

    /// Takes the pages of the PDF `bytes` out of it, or says why that is not read.
    fn take_pages(&mut self, bytes: &[u8]) -> Result<(), LeftOut> {
        let left =
            Pages::of(bytes).and_then(|Pages(pages)| self.pages.checked_sub(pages));
        self.pages = left.ok_or(LeftOut::Long)?;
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
    /// They without a terminal's commands, where those alone keep them from being a text: a build's log is full of the
    /// codes that colour it.
    fn uncoloured(self) -> FileBytes {
        let text = match FileKind::of(&self.0) {
            FileKind::Other => str::from_utf8(&self.0).map(str::uncoloured),
            _ => return self,
        };
        match text {
            Ok(text) if !text.is_empty() && FileKind::is_plain(&text) => {
                FileBytes(text.into_owned().into_bytes())
            }
            _ => self,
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
    /// It is a PDF of too many pages, or of a number that can't be told.
    Long,
    /// It is a PDF that holds more than an answer may cost.
    Heavy,
    /// It is a PDF, and nobody could count how much it holds.
    Uncounted,
    /// Enough others are read.
    Many,
    /// Slack names no address that may be opened, or no size.
    Unoffered,
    /// Slack refuses to say where it lies.
    Refused,
    /// Its download failed.
    Unloaded,
    /// It came in another size than Slack said.
    OtherSize,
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
            LeftOut::Long => {
                return write!(
                    f,
                    "it is too long, or doesn't say how many pages it has: of a message's PDFs {} pages are read at most",
                    Allowance::PAGES
                );
            }
            LeftOut::Heavy => {
                "it holds too much to be read for one answer. Please send the part that matters"
            }
            LeftOut::Uncounted => {
                "how much it holds could not be counted. Please try again later"
            }
            LeftOut::Many => "four are read at most",
            LeftOut::Unoffered => "Slack does not offer it for download",
            LeftOut::Refused => "Slack refuses to show it to me",
            LeftOut::Unloaded => "it did not load. Please try again later",
            LeftOut::OtherSize => {
                "it arrived in another size than Slack says. Please send it again"
            }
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
    /// The file of `bytes`, where a session may read it, a log without its colours. The pages of a PDF are taken out of
    /// `left`. A text with a credential, by the patterns of `approvals`, stays out as a whole.
    pub fn of(
        bytes: FileBytes,
        left: &mut Allowance,
        approvals: &Approvals,
    ) -> FileContent {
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
                match places.any(|place| place == LOCK) {
                    true => Some(LeftOut::Locked),
                    false => left.take_pages(&bytes.0).err(),
                }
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
    /// Whether it lay inside an e-mail that came there: whoever posted that only forwarded it.
    #[serde(default, skip_serializing_if = "ops::Not::not")]
    pub in_mail: bool,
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
            came_with: match (self.in_mail, self.earlier) {
                (true, true) => "an e-mail in the thread",
                (true, false) => "an e-mail beside the question",
                (false, true) => "the thread",
                (false, false) => "the question",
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
        let place = |file: &GivenFile| match (file.in_mail, file.earlier) {
            (true, true) => ", inside an e-mail from before in this thread",
            (true, false) => ", inside an e-mail",
            (false, true) => ", from before in this thread",
            (false, false) => "",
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
