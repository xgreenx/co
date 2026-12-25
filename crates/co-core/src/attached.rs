//! A file that the owner's words or a text for them carry: its sum, its name and what it is.

use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{Hex as _, WrittenOut};

/// The SHA-256 of a file's bytes, which names it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Sum(String);

/// A text that is no file's sum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("not a file's sum: 64 digits of 0 to 9 and a to f")]
pub struct NotASum;

impl Sum {
    /// How many hex digits it has.
    const DIGITS: usize = 64;
}

crate::checked_text!(Sum, |text| text.len() == Sum::DIGITS && text.is_hex(), NotASum, |_| {
    NotASum
});

impl From<[u8; 32]> for Sum {
    /// The sum that a hasher gave.
    fn from(sum: [u8; 32]) -> Sum {
        Sum(hex::encode(sum))
    }
}

/// What the computer it came from called a file: one line, with each character a reader does not see written out. It names
/// nothing on this machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub struct FileName(String);

impl FileName {
    /// The most characters it keeps.
    const LONGEST: usize = 200;
}

impl From<String> for FileName {
    fn from(name: String) -> FileName {
        let seen = WrittenOut(&name.replace(char::is_control, "?")).to_string();
        let short: String = seen.trim().chars().take(FileName::LONGEST).collect();
        FileName(match short.trim_end() {
            "" => "a file".to_owned(),
            name => name.to_owned(),
        })
    }
}

impl From<FileName> for String {
    fn from(name: FileName) -> String {
        name.0
    }
}

impl fmt::Display for FileName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a file is, by its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    /// A PNG picture.
    Png,
    /// A JPEG picture.
    Jpeg,
    /// A WebP picture.
    Webp,
    /// A GIF picture.
    Gif,
    /// A PDF document.
    Pdf,
    /// Plain text in UTF-8, whatever language it is written in.
    Text,
    /// Anything else, and a kind that a later `co` wrote.
    #[serde(other)]
    Other,
}

impl FileKind {
    /// Every kind.
    pub const ALL: [FileKind; 7] = [
        FileKind::Png,
        FileKind::Jpeg,
        FileKind::Webp,
        FileKind::Gif,
        FileKind::Pdf,
        FileKind::Text,
        FileKind::Other,
    ];

    /// The ending of its name on this machine.
    pub fn ending(self) -> &'static str {
        match self {
            FileKind::Png => "png",
            FileKind::Jpeg => "jpg",
            FileKind::Webp => "webp",
            FileKind::Gif => "gif",
            FileKind::Pdf => "pdf",
            FileKind::Text => "txt",
            FileKind::Other => "bin",
        }
    }

    /// The type a browser is told.
    pub fn content_type(self) -> &'static str {
        match self {
            FileKind::Png => "image/png",
            FileKind::Jpeg => "image/jpeg",
            FileKind::Webp => "image/webp",
            FileKind::Gif => "image/gif",
            FileKind::Pdf => "application/pdf",
            FileKind::Text => "text/plain; charset=utf-8",
            FileKind::Other => "application/octet-stream",
        }
    }

    /// Whether a browser shows it under a policy that lets it do nothing; any other is only saved. Chrome opens no PDF
    /// there.
    pub fn shows(self) -> bool {
        !matches!(self, FileKind::Pdf | FileKind::Other)
    }

    /// The kind whose files begin as `head` does.
    pub fn begun(head: &[u8]) -> Option<FileKind> {
        match head {
            [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some(FileKind::Png),
            [0xff, 0xd8, 0xff, ..] => Some(FileKind::Jpeg),
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(FileKind::Webp),
            [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some(FileKind::Gif),
            [b'%', b'P', b'D', b'F', b'-', ..] => Some(FileKind::Pdf),
            _ => None,
        }
    }
}

impl fmt::Display for FileKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            FileKind::Png | FileKind::Jpeg | FileKind::Webp | FileKind::Gif => "a picture",
            FileKind::Pdf => "a PDF",
            FileKind::Text => "a text",
            FileKind::Other => "a file",
        })
    }
}

/// A file picked for a text, once it is stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Picked {
    /// Its sum.
    pub sum: Sum,
    /// Its name.
    pub name: FileName,
}

/// A file that a text carries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attached {
    /// Its sum.
    pub sum: Sum,
    /// Its name.
    pub name: FileName,
    /// What it is.
    pub kind: FileKind,
    /// How many bytes it has.
    pub size: u64,
}

impl Attached {
    /// Whether this is what `picked` names.
    pub fn is(&self, picked: &Picked) -> bool {
        self.sum == picked.sum && self.name == picked.name
    }
}
