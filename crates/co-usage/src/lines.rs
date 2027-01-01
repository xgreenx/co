//! A log's whole lines past an offset, a piece at a time: a line still being written waits.

use std::{
    fs::File,
    io::{
        self,
        ErrorKind,
        Read as _,
        Seek as _,
        SeekFrom,
    },
    path::Path,
};

use co_sys::{
    PlainFile as _,
    PlainFolder,
};
use memmap2::MmapMut;

/// The most a reader's pages keep between reads: those a line longer than that grew are let go at the next read.
const KEPT: usize = 128 * 1024 * 1024;

/// Reads logs' whole lines into pages it maps itself and keeps between reads, so reading a long log maps its piece once
/// rather than once a piece. The pages grow to what a read can take, doubling but never past the read's limit, so they
/// hold at most one piece; once let go they leave the process's footprint, where a freed allocation that size stays
/// on macOS.
#[derive(Debug, Default)]
pub struct Reader {
    /// The mapped pages: none before the first read and after a release.
    pages: Option<MmapMut>,
    /// The bytes of them the last read filled.
    filled: usize,
}

/// The whole lines a read found, and the offset after the last of them.
#[derive(Debug)]
pub struct Piece<'a> {
    /// The lines, each ending in `\n`.
    pub lines: &'a [u8],
    /// Where the next read starts.
    pub end: u64,
}

impl Reader {
    /// The whole lines past `offset` in at most `limit` bytes, and the offset after the last; a line still being
    /// written waits. Only a regular file is read, never through a link, so a FIFO or a link to a device left under a
    /// log's name reads as empty. A line longer than `limit` is skipped or, with `whole`, read on in `limit` pieces to
    /// its end.
    pub fn read(
        &mut self,
        path: &Path,
        offset: u64,
        limit: u64,
        whole: bool,
    ) -> Piece<'_> {
        self.read_opened(path, path.open_plain(), (offset, limit, whole))
    }

    /// The same of the log at `path` below the folder `base`, reached through no link there: who writes the log makes the folders
    /// on the way too.
    pub fn read_below(
        &mut self,
        base: &Path,
        path: &Path,
        (offset, limit, whole): (u64, u64, bool),
    ) -> Piece<'_> {
        let opened = || {
            let below = path.strip_prefix(base).map_err(io::Error::other)?;
            let (folder, name) =
                below.parent().zip(below.file_name()).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "a log needs a name")
                })?;
            PlainFolder::below(base, folder)?.open_plain(name)
        };
        self.read_opened(path, opened(), (offset, limit, whole))
    }

    fn read_opened(
        &mut self,
        path: &Path,
        opened: io::Result<Option<File>>,
        (offset, limit, whole): (u64, u64, bool),
    ) -> Piece<'_> {
        if self.capacity() > KEPT {
            self.pages = None;
        }
        self.filled = 0;
        let Ok(Some(file)) = opened else {
            return Piece {
                lines: &[],
                end: offset,
            };
        };
        match self.fill(&file, offset, limit, whole) {
            Ok(end) => Piece {
                lines: self.lines(),
                end,
            },
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "co usage: read again at the next answer");
                self.filled = 0;
                Piece {
                    lines: &[],
                    end: offset,
                }
            }
        }
    }

    /// The bytes its pages hold.
    pub fn capacity(&self) -> usize {
        self.pages.as_ref().map_or(0, |pages| pages.len())
    }

    /// Unmaps the pages: the next read maps what it takes.
    pub fn release(&mut self) {
        self.pages = None;
        self.filled = 0;
    }

    /// The bytes the last read filled.
    fn lines(&self) -> &[u8] {
        self.pages
            .as_ref()
            .map_or(&[], |pages| &pages[..self.filled])
    }

    /// Reads `file`'s whole lines past `offset` into the pages and returns the offset after them.
    fn fill(
        &mut self,
        file: &File,
        offset: u64,
        limit: u64,
        whole: bool,
    ) -> io::Result<u64> {
        let meta = file.metadata()?;
        let mut file = file;
        file.seek(SeekFrom::Start(offset))?;
        let piece = usize::try_from(limit).unwrap_or(usize::MAX);
        let left =
            usize::try_from(meta.len().saturating_sub(offset)).unwrap_or(usize::MAX);
        self.take(file, left.min(piece), piece)?;
        let full = self.filled == piece;
        if whole && full && memchr::memchr(b'\n', self.lines()).is_none() {
            loop {
                let before = self.filled;
                self.take(file, before.saturating_add(piece), usize::MAX)?;
                if self.filled == before
                    || memchr::memchr(b'\n', &self.lines()[before..]).is_some()
                {
                    break;
                }
            }
        }
        let end = memchr::memrchr(b'\n', self.lines()).map_or(0, |at| at + 1);
        if end == 0 && full && !whole {
            self.filled = 0;
            return Ok(offset + limit);
        }
        self.filled = end;
        Ok(offset + end as u64)
    }

    /// Reads on from `file` until the pages hold `upto` bytes or it ends, first growing them to `upto`: to twice what
    /// they held, never past `most`, and never short of `upto`.
    fn take(&mut self, mut file: &File, upto: usize, most: usize) -> io::Result<()> {
        let held = self.capacity();
        if upto > held {
            let mut grown =
                MmapMut::map_anon(held.saturating_mul(2).min(most).max(upto))?;
            grown[..self.filled].copy_from_slice(self.lines());
            self.pages = Some(grown);
        }
        let Some(pages) = self.pages.as_mut() else {
            return Ok(());
        };
        while self.filled < upto {
            match file.read(&mut pages[self.filled..upto]) {
                Ok(0) => break,
                Ok(read) => self.filled += read,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

impl<'a> Piece<'a> {
    /// Its lines, without their ends; empty ones left out.
    pub fn each(&self) -> impl Iterator<Item = &'a [u8]> + 'a {
        self.lines
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
    }
}
