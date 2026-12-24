//! The files the owner sends with a word, as this machine keeps them: each once, under the sum of its bytes.

use std::collections::BTreeSet;
use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::str::{self, FromStr};

use co_core::WrittenOut;
use jiff::{SignedDuration, Timestamp};
use rustix::fs::statvfs;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::door::Random as _;

/// The most bytes one file has.
pub const LARGEST: u64 = 50 * 1024 * 1024;
/// The most files one word carries.
pub const MOST: usize = 10;
/// How long a file waits for a word that names it.
const WAITS: SignedDuration = SignedDuration::from_hours(24);
/// How long after its last byte a file that did not arrive whole goes.
const HALF: SignedDuration = SignedDuration::from_hours(1);
/// The most bytes that wait for a word together.
const WAITING: u64 = 10 * LARGEST;
/// How many bytes the disk keeps free beside the files.
const SPARE: u64 = 1024 * 1024 * 1024;
/// How a file is named until it is whole.
const PART: &str = "part";
/// How many of its first bytes tell what a file is.
const HEAD: usize = 12;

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

impl FromStr for Sum {
    type Err = NotASum;

    fn from_str(text: &str) -> Result<Sum, NotASum> {
        let hex = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
        match text.len() == Sum::DIGITS && text.bytes().all(hex) {
            true => Ok(Sum(text.to_owned())),
            false => Err(NotASum),
        }
    }
}

impl TryFrom<String> for Sum {
    type Error = NotASum;

    fn try_from(text: String) -> Result<Sum, NotASum> {
        text.parse()
    }
}

impl From<Sum> for String {
    fn from(sum: Sum) -> String {
        sum.0
    }
}

impl fmt::Display for Sum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What the owner's computer called a file: one line, with each character a reader does not see written out. It names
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
    const ALL: [FileKind; 7] = [
        FileKind::Png,
        FileKind::Jpeg,
        FileKind::Webp,
        FileKind::Gif,
        FileKind::Pdf,
        FileKind::Text,
        FileKind::Other,
    ];

    /// The ending of its name on this machine.
    fn ending(self) -> &'static str {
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
    fn begun(head: &[u8]) -> Option<FileKind> {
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

/// A size as a person reads it: `340 KB`.
struct Size(u64);

impl fmt::Display for Size {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            bytes @ ..1_000 => write!(f, "{bytes} bytes"),
            bytes @ ..1_000_000 => write!(f, "{} KB", bytes.div_ceil(1_000)),
            bytes => write!(f, "{} MB", bytes.div_ceil(1_000_000)),
        }
    }
}

/// A file the owner picked for a word, once it is stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Picked {
    /// Its sum.
    pub sum: Sum,
    /// Its name.
    pub name: FileName,
}

/// A file a word carries.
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

impl fmt::Display for Attached {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({}, {})", self.kind, self.name, Size(self.size))
    }
}

/// A stored file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    /// Its sum.
    pub sum: Sum,
    /// What it is.
    pub kind: FileKind,
    /// How many bytes it has.
    pub size: u64,
}

/// The folder of the owner's files.
#[derive(Clone, Debug)]
pub struct Files {
    folder: PathBuf,
}

impl Files {
    /// The files of the words kept in `words`.
    pub fn beside(words: &Path) -> Files {
        Files {
            folder: words.join("files"),
        }
    }

    /// Where the file with this sum lies, whatever kind it was found to be; none where there is none.
    pub fn path(&self, sum: &Sum) -> io::Result<Option<PathBuf>> {
        let listed = match fs::read_dir(&self.folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            listed => listed?,
        };
        for entry in listed {
            let path = entry?.path();
            if path.file_stem().is_some_and(|stem| stem == sum.0.as_str()) {
                return Ok(Some(path));
            }
        }
        Ok(None)
    }

    /// The file with this sum; none where there is none.
    pub fn get(&self, sum: &Sum) -> io::Result<Option<Stored>> {
        let Some(path) = self.path(sum)? else { return Ok(None) };
        let found = fs::symlink_metadata(&path)?;
        let ending = path.extension().unwrap_or_default();
        let kind = FileKind::ALL.into_iter().find(|kind| ending == kind.ending());
        Ok(found.is_file().then(|| Stored {
            sum: sum.clone(),
            kind: kind.unwrap_or(FileKind::Other),
            size: found.len(),
        }))
    }

    /// Makes the folder where there is none: nobody else reads in it.
    fn make(&self) -> io::Result<()> {
        DirBuilder::new().recursive(true).mode(0o700).create(&self.folder)
    }

    /// A new file, which takes its bytes as they are written to it.
    pub fn receive(&self) -> io::Result<Incoming<'_>> {
        self.make()?;
        let path = self
            .folder
            .join(format!("{}.{PART}", hex::encode(<[u8; 16]>::random()?)));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        Ok(Incoming {
            files: self,
            part: Part(path),
            file,
            sum: Sha256::new(),
            size: 0,
            seen: Seen::default(),
        })
    }

    /// Deletes each file that no word of `named` names for a day, and each that stopped arriving an hour ago. Whether
    /// there is room for one more that waits, on the disk too.
    pub(crate) fn tidy(&self, named: &BTreeSet<&Sum>, now: Timestamp) -> io::Result<bool> {
        self.make()?;
        let mut waiting = 0;
        for entry in fs::read_dir(&self.folder)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some((stem, ending)) = name.to_str().and_then(|name| name.split_once('.')) else {
                continue;
            };
            let stays = match (ending, stem.parse::<Sum>()) {
                (PART, _) => HALF,
                (_, Ok(sum)) if !named.contains(&sum) => WAITS,
                _ => continue,
            };
            // An upload that ends meanwhile takes its part with it.
            let Ok(found) = entry.metadata() else { continue };
            let written = Timestamp::try_from(found.modified()?).map_err(io::Error::other)?;
            if now.duration_since(written) < stays {
                waiting += found.len();
                continue;
            }
            fs::remove_file(entry.path())?;
        }
        let disk = statvfs(&self.folder)?;
        Ok(waiting + LARGEST <= WAITING && disk.f_bavail * disk.f_frsize >= LARGEST + SPARE)
    }
}

/// A file as it arrives. Dropped before it is kept, it leaves nothing.
pub struct Incoming<'f> {
    files: &'f Files,
    part: Part,
    file: File,
    sum: Sha256,
    size: u64,
    seen: Seen,
}

/// The path of a file that is not whole, deleted with it.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        // Once kept, it has another name.
        if let Err(error) = fs::remove_file(&self.0)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(path = %self.0.display(), %error, "a file that did not arrive whole stays an hour");
        }
    }
}

impl Write for Incoming<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.size + bytes.len() as u64 > LARGEST {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let written = self.file.write(bytes)?;
        let bytes = &bytes[..written];
        self.sum.update(bytes);
        self.seen.see(bytes);
        self.size += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Incoming<'_> {
    /// Gives it its name: on disk before it returns. The same bytes sent before are the same file, which waits for a word
    /// anew.
    pub fn keep(self) -> io::Result<Stored> {
        let stored = Stored {
            sum: Sum(hex::encode(self.sum.finalize())),
            kind: self.seen.kind(),
            size: self.size,
        };
        self.file.sync_all()?;
        let name = format!("{}.{}", stored.sum, stored.kind.ending());
        fs::rename(&self.part.0, self.files.folder.join(name))?;
        File::open(&self.files.folder)?.sync_all()?;
        Ok(stored)
    }
}

/// What the bytes seen so far say of a file's kind.
struct Seen {
    /// The first of them.
    head: Vec<u8>,
    /// Whether all but `cut` is plain text.
    text: bool,
    /// The last of them, where they stop inside a character.
    cut: Vec<u8>,
}

impl Default for Seen {
    fn default() -> Seen {
        Seen {
            head: Vec::new(),
            text: true,
            cut: Vec::new(),
        }
    }
}

impl Seen {
    fn see(&mut self, bytes: &[u8]) {
        let more = HEAD.saturating_sub(self.head.len()).min(bytes.len());
        self.head.extend_from_slice(&bytes[..more]);
        if !self.text {
            return;
        }
        self.cut.extend_from_slice(bytes);
        let whole = match str::from_utf8(&self.cut) {
            Ok(text) => text.len(),
            Err(error) if error.error_len().is_none() => error.valid_up_to(),
            Err(_) => {
                self.text = false;
                self.cut.clear();
                return;
            }
        };
        let plain = |text: &str| !text.contains(|c: char| c.is_control() && !matches!(c, '\n' | '\r' | '\t'));
        self.text = str::from_utf8(&self.cut[..whole]).is_ok_and(plain);
        self.cut.drain(..whole);
    }

    fn kind(&self) -> FileKind {
        let text = (self.text && self.cut.is_empty()).then_some(FileKind::Text);
        FileKind::begun(&self.head).or(text).unwrap_or(FileKind::Other)
    }
}
