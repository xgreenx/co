//! Where a read of a transcript stopped, so the next read takes only the lines appended since.

use std::{
    fs::File,
    io::{
        self,
        BufRead,
        BufReader,
        ErrorKind,
        Read as _,
        Seek,
        SeekFrom,
        Take,
    },
    os::unix::fs::{
        FileExt,
        MetadataExt,
    },
};

use serde::{
    Deserialize,
    Serialize,
    de::IgnoredAny,
};

use crate::backwards::Backwards;

/// How many bytes before a place's offset it keeps, to tell a transcript that grew from one written anew.
const SEAL: usize = 64;
/// How much of a transcript one read from the disk takes.
const CHUNK: usize = 64 * 1024;

/// Where a read of a transcript stopped: the file's inode, the offset past the last whole line it read, and the bytes
/// just before that offset, which a rewrite changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// The transcript's inode.
    pub ino: u64,
    /// The offset past the last whole line read.
    pub offset: u64,
    /// The bytes just before the offset, at most 64.
    pub seal: Vec<u8>,
}

/// The lines of a transcript past a place, read forwards up to the length it had when opened, so a line written
/// during the read is left whole for the next one.
pub(crate) struct Forward {
    lines: BufReader<Take<File>>,
    ino: u64,
    began: u64,
    offset: u64,
    seal: Vec<u8>,
    buffer: Vec<u8>,
}

/// One line read forwards: its bytes without the newline, where it starts, and whether it ends in a newline; the
/// transcript's last line may not yet.
pub(crate) struct Read<'a> {
    pub(crate) line: &'a [u8],
    pub(crate) start: u64,
    pub(crate) whole: bool,
}

impl Forward {
    /// The lines past `after` of the transcript `file`, or all of them when `after` is none or names another file, a
    /// shorter one, or one whose bytes before it changed.
    pub(crate) fn open(mut file: File, after: Option<&Place>) -> io::Result<Self> {
        let metadata = file.metadata()?;
        let ino = metadata.ino();
        let (offset, seal) = match after {
            Some(place) if place.ino == ino && place.holds(&file)? => {
                (place.offset, place.seal.clone())
            }
            _ => (0, Vec::new()),
        };
        file.seek(SeekFrom::Start(offset))?;
        Ok(Self {
            lines: BufReader::with_capacity(
                CHUNK,
                file.take(metadata.len().saturating_sub(offset)),
            ),
            ino,
            began: offset,
            offset,
            seal,
            buffer: Vec::new(),
        })
    }

    /// The next line; the last one may be unfinished, and the place stays before it.
    pub(crate) fn line(&mut self) -> io::Result<Option<Read<'_>>> {
        self.buffer.clear();
        if self.lines.read_until(b'\n', &mut self.buffer)? == 0 {
            return Ok(None);
        }
        let start = self.offset;
        let whole = self.buffer.last() == Some(&b'\n');
        if whole {
            self.offset += self.buffer.len() as u64;
            let keep = self.buffer.len().min(SEAL);
            self.seal
                .extend_from_slice(&self.buffer[self.buffer.len() - keep..]);
            let over = self.seal.len().saturating_sub(SEAL);
            self.seal.drain(..over);
            self.buffer.pop();
        }
        Ok(Some(Read {
            line: &self.buffer,
            start,
            whole,
        }))
    }

    /// The offset the read began at: its place's, or 0 when it reads the whole transcript.
    pub(crate) fn began(&self) -> u64 {
        self.began
    }

    /// Where the read stopped: past the last whole line.
    pub(crate) fn place(self) -> Place {
        Place {
            ino: self.ino,
            offset: self.offset,
            seal: self.seal,
        }
    }
}

impl Place {
    /// The end of the transcript `file`: past its last whole line.
    pub(crate) fn end(file: &File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        let offset =
            Backwards::<IgnoredAny>::before(file.try_clone()?, metadata.len(), &[])?
                .line_start(metadata.len())?
                .0;
        let start = offset.saturating_sub(SEAL as u64);
        let mut seal = vec![0; usize::try_from(offset - start).unwrap_or(SEAL)];
        file.read_exact_at(&mut seal, start)?;
        Ok(Self {
            ino: metadata.ino(),
            offset,
            seal,
        })
    }

    /// Whether the file still holds the place's seal just before its offset.
    fn holds(&self, file: &File) -> io::Result<bool> {
        let Some(start) = self.offset.checked_sub(self.seal.len() as u64) else {
            return Ok(false);
        };
        let mut found = vec![0; self.seal.len()];
        match file.read_exact_at(&mut found, start) {
            Ok(()) => Ok(found == self.seal),
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => Ok(false),
            Err(error) => Err(error),
        }
    }
}
