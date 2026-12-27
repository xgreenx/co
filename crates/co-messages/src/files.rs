//! The files that go with the owner's words and with the answers to them, as this machine keeps them: each once, under
//! the sum of its bytes.

mod handed;

use std::{
    fmt,
    fs::{
        self,
        File,
        OpenOptions,
    },
    io::{
        self,
        Write,
    },
    os::unix::fs::OpenOptionsExt,
    path::{
        Path,
        PathBuf,
    },
    str,
};

use co_core::IfThere as _;
pub use co_core::attached::{
    Attached,
    FileKind,
    FileName,
    NotASum,
    Sum,
};
use co_sys::{
    Bytes,
    FreeSpace as _,
    OwnFolder as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest,
    Sha256,
};

pub use self::handed::{
    Handing,
    Laid,
    LaidName,
    NotALaidName,
};
use crate::door::Random as _;

/// The most bytes one file has.
pub const LARGEST: u64 = 50 * 1024 * 1024;
/// The most files that go with one word or one answer.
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

/// How a file of a kind is stored and sent.
pub trait StoredAs: Sized {
    /// Every kind.
    const ALL: [FileKind; 7];

    /// The ending of its name on this machine.
    fn ending(self) -> &'static str;

    /// The type a browser is told.
    fn content_type(self) -> &'static str;

    /// Whether a browser shows it under a policy that lets it do nothing; any other is only saved.
    fn shows(self) -> bool;

    /// The kind whose files begin as `head` does.
    fn begun(head: &[u8]) -> Option<FileKind>;
}

impl StoredAs for FileKind {
    const ALL: [FileKind; 7] = [
        FileKind::Png,
        FileKind::Jpeg,
        FileKind::Webp,
        FileKind::Gif,
        FileKind::Pdf,
        FileKind::Text,
        FileKind::Other,
    ];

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

    fn content_type(self) -> &'static str {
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

    fn shows(self) -> bool {
        self != FileKind::Other
    }

    fn begun(head: &[u8]) -> Option<FileKind> {
        match head {
            [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => {
                Some(FileKind::Png)
            }
            [0xff, 0xd8, 0xff, ..] => Some(FileKind::Jpeg),
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'E',
                b'B',
                b'P',
                ..,
            ] => Some(FileKind::Webp),
            [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some(FileKind::Gif),
            [b'%', b'P', b'D', b'F', b'-', ..] => Some(FileKind::Pdf),
            _ => None,
        }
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

impl From<Attached> for Picked {
    fn from(Attached { sum, name, .. }: Attached) -> Picked {
        Picked { sum, name }
    }
}

impl Picked {
    /// Whether `file` is what this names.
    pub fn names(&self, file: &Attached) -> bool {
        self.sum == file.sum && self.name == file.name
    }
}

/// A file as a person reads it: what it is, its name and its size.
pub struct Described<'a>(pub &'a Attached);

impl fmt::Display for Described<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Attached {
            name, kind, size, ..
        } = self.0;
        write!(f, "{kind} ({name}, {})", Bytes(*size))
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

impl Stored {
    /// The file as it goes with a word or an answer, under `name`.
    pub fn named(self, name: impl Into<FileName>) -> Attached {
        let Stored { sum, kind, size } = self;
        let name = name.into();
        Attached {
            sum,
            name,
            kind,
            size,
        }
    }
}

/// The folder of the files.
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
        let Some(listed) = fs::read_dir(&self.folder).if_there()? else {
            return Ok(None);
        };
        let sum = sum.to_string();
        for entry in listed {
            let path = entry?.path();
            if path.file_stem().is_some_and(|stem| stem == sum.as_str()) {
                return Ok(Some(path));
            }
        }
        Ok(None)
    }

    /// The file with this sum; none where there is none.
    pub fn get(&self, sum: &Sum) -> io::Result<Option<Stored>> {
        let Some(path) = self.path(sum)? else {
            return Ok(None)
        };
        let found = fs::symlink_metadata(&path)?;
        let ending = path.extension().unwrap_or_default();
        let kind = FileKind::ALL
            .into_iter()
            .find(|kind| ending == kind.ending());
        Ok(found.is_file().then(|| Stored {
            sum: sum.clone(),
            kind: kind.unwrap_or(FileKind::Other),
            size: found.len(),
        }))
    }

    /// `picked` as this machine holds it; none where it doesn't.
    pub(crate) fn attached(&self, picked: &Picked) -> io::Result<Option<Attached>> {
        let stored = self.get(&picked.sum)?;
        Ok(stored.map(|stored| stored.named(picked.name.clone())))
    }

    /// Whether the disk has room for one more file.
    fn fits(&self) -> io::Result<bool> {
        self.make()?;
        Ok(self.folder.free_space()? >= LARGEST + SPARE)
    }

    /// Makes the folder where there is none: nobody else reads in it.
    fn make(&self) -> io::Result<()> {
        self.folder.make_own()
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

    /// Deletes each file that `named` denies and that waited a day, and each that stopped arriving an hour ago. Whether
    /// there is room for one more that waits, on the disk too.
    pub(crate) fn tidy(
        &self,
        named: impl Fn(&Sum) -> bool,
        now: Timestamp,
    ) -> io::Result<bool> {
        self.make()?;
        let mut waiting = 0;
        for entry in fs::read_dir(&self.folder)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some((stem, ending)) =
                name.to_str().and_then(|name| name.split_once('.'))
            else {
                continue;
            };
            let stays = match (ending, stem.parse::<Sum>()) {
                (PART, _) => HALF,
                (_, Ok(sum)) if !named(&sum) => WAITS,
                _ => continue,
            };
            // An upload that ends meanwhile takes its part with it.
            let Ok(found) = entry.metadata() else {
                continue
            };
            let written =
                Timestamp::try_from(found.modified()?).map_err(io::Error::other)?;
            if now.duration_since(written) < stays {
                waiting += found.len();
                continue;
            }
            fs::remove_file(entry.path())?;
        }
        Ok(waiting + LARGEST <= WAITING && self.fits()?)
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
        if let Err(error) = fs::remove_file(&self.0).if_there() {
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
            sum: Sum::from(<[u8; 32]>::from(self.sum.finalize())),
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
        let plain = |text: &str| {
            !text.contains(|c: char| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        };
        self.text = str::from_utf8(&self.cut[..whole]).is_ok_and(plain);
        self.cut.drain(..whole);
    }

    fn kind(&self) -> FileKind {
        let text = (self.text && self.cut.is_empty()).then_some(FileKind::Text);
        FileKind::begun(&self.head)
            .or(text)
            .unwrap_or(FileKind::Other)
    }
}
