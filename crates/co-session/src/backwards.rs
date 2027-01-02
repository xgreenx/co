//! A transcript's entries read from its end.

use std::{
    fs::File,
    io,
    marker::PhantomData,
    mem,
    os::unix::fs::FileExt,
};

use memchr::{
    memmem,
    memrchr,
};
use serde::de::DeserializeOwned;

use crate::loose::JsonLine;

/// How much of a transcript one read takes while finding where a line starts.
const CHUNK: u64 = 64 * 1024;

/// A transcript's entries from its end whose line holds one of `kinds`. A line's bounds are found a chunk at a time,
/// and only a line that holds a kind is read whole, so a long line of another kind costs no copy. A line that does
/// not parse as a `T` is passed over; bytes appended after the open are left for the next read.
pub(crate) struct Backwards<'a, T> {
    file: File,
    /// Where the next line back ends; none once the first line is read.
    end: Option<u64>,
    kinds: &'a [&'a [u8]],
    chunk: Chunk,
    entries: PhantomData<T>,
}

/// The chunk read last: most lines are far shorter than one, so the next lines back stand in it too.
#[derive(Default)]
struct Chunk {
    start: u64,
    bytes: Vec<u8>,
}

impl Chunk {
    /// The bytes before `stop`, from where the chunk starts; none where it does not hold the last of them.
    fn before(&self, stop: u64) -> Option<&[u8]> {
        let held = usize::try_from(stop.checked_sub(self.start)?).ok()?;
        self.bytes.get(..held).filter(|held| !held.is_empty())
    }

    /// Reads the one of `file` that ends at `stop`.
    fn read(&mut self, file: &File, stop: u64) -> io::Result<()> {
        self.start = stop.saturating_sub(CHUNK);
        let mut bytes = mem::take(&mut self.bytes);
        bytes.resize(usize::try_from(stop - self.start).unwrap_or(0), 0);
        file.read_exact_at(&mut bytes, self.start)?;
        self.bytes = bytes;
        Ok(())
    }
}

impl<'a, T> Backwards<'a, T> {
    /// The entries of the lines of `file` before the line that starts at `offset`, nearest first; those of a file cut
    /// shorter than `offset` from its end.
    pub(crate) fn before(
        file: File,
        offset: u64,
        kinds: &'a [&'a [u8]],
    ) -> io::Result<Self> {
        let end = offset.min(file.metadata()?.len()).checked_sub(1);
        Ok(Self {
            file,
            end,
            kinds,
            chunk: Chunk::default(),
            entries: PhantomData,
        })
    }

    /// Where the line starts that was read last, or the end of the file before the first one.
    pub(crate) fn at(&self) -> u64 {
        self.end.map_or(0, |end| end + 1)
    }

    /// Where the line ending at `end` starts, and whether it holds one of the kinds.
    pub(crate) fn line_start(&mut self, end: u64) -> io::Result<(u64, bool)> {
        let longest = self.kinds.iter().map(|kind| kind.len()).max().unwrap_or(0);
        // The first bytes of the line as far as it is read, for a kind that straddles two chunks.
        let mut after: Vec<u8> = Vec::new();
        let mut holds = false;
        let mut stop = end;
        while stop > 0 {
            if self.chunk.before(stop).is_none() {
                self.chunk.read(&self.file, stop)?;
            }
            let start = self.chunk.start;
            let chunk = self.chunk.before(stop).unwrap_or_default();
            let newline = memrchr(b'\n', chunk);
            let from = newline.map_or(0, |at| at + 1);
            let mut seen = chunk[from..].to_vec();
            seen.extend_from_slice(&after);
            holds = holds
                || self
                    .kinds
                    .iter()
                    .any(|kind| memmem::find(&seen, kind).is_some());
            if let Some(at) = newline {
                return Ok((start + at as u64 + 1, holds));
            }
            seen.truncate(longest.saturating_sub(1));
            after = seen;
            stop = start;
        }
        Ok((0, holds))
    }

    /// Where the next line back that holds one of the kinds starts and ends.
    fn span(&mut self) -> io::Result<Option<(u64, u64)>> {
        while let Some(end) = self.end {
            let (start, holds) = self.line_start(end)?;
            self.end = start.checked_sub(1);
            if holds {
                return Ok(Some((start, end)));
            }
        }
        Ok(None)
    }

    fn read(&self, start: u64, end: u64) -> io::Result<Vec<u8>> {
        let mut line = vec![0; usize::try_from(end - start).unwrap_or(0)];
        self.file.read_exact_at(&mut line, start)?;
        Ok(line)
    }
}

impl<T: DeserializeOwned> Backwards<'_, T> {
    /// The next line back that holds one of the kinds: its entry, or why it is none.
    pub(crate) fn line(&mut self) -> io::Result<Option<serde_json::Result<T>>> {
        let Some((start, end)) = self.span()? else {
            return Ok(None);
        };
        Ok(Some(JsonLine(&self.read(start, end)?).parse()))
    }
}

impl<T: DeserializeOwned> Iterator for Backwards<'_, T> {
    type Item = io::Result<T>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            match self.line().transpose()? {
                Ok(Ok(entry)) => return Some(Ok(entry)),
                Ok(Err(_)) => {}
                Err(error) => return Some(Err(error)),
            }
        }
    }
}
