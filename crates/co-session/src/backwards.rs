//! A transcript's entries read from its end.

use std::fs::File;
use std::io;
use std::marker::PhantomData;
use std::os::unix::fs::FileExt;

use memchr::{memmem, memrchr};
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
    entries: PhantomData<T>,
}

impl<'a, T> Backwards<'a, T> {
    /// The entries of the lines of `file` before the line that starts at `offset`, nearest first; those of a file cut
    /// shorter than `offset` from its end.
    pub(crate) fn before(file: File, offset: u64, kinds: &'a [&'a [u8]]) -> io::Result<Self> {
        let end = offset.min(file.metadata()?.len()).checked_sub(1);
        Ok(Self {
            file,
            end,
            kinds,
            entries: PhantomData,
        })
    }

    /// Where the line ending at `end` starts, and whether it holds one of the kinds.
    pub(crate) fn line_start(&self, end: u64) -> io::Result<(u64, bool)> {
        let longest = self.kinds.iter().map(|kind| kind.len()).max().unwrap_or(0);
        // The first bytes of the chunk read before, for a kind that straddles two chunks.
        let mut after: Vec<u8> = Vec::new();
        let mut holds = false;
        let mut stop = end;
        while stop > 0 {
            let start = stop.saturating_sub(CHUNK);
            let mut chunk = vec![0; usize::try_from(stop - start).unwrap_or(0)];
            self.file.read_exact_at(&mut chunk, start)?;
            let newline = memrchr(b'\n', &chunk);
            let from = newline.map_or(0, |at| at + 1);
            let mut seen = chunk[from..].to_vec();
            seen.extend_from_slice(&after);
            holds = holds || self.kinds.iter().any(|kind| memmem::find(&seen, kind).is_some());
            if let Some(at) = newline {
                return Ok((start + at as u64 + 1, holds));
            }
            after = chunk[..chunk.len().min(longest.saturating_sub(1))].to_vec();
            stop = start;
        }
        Ok((0, holds))
    }

    /// Where the next line back that holds one of the kinds starts; none once no line before holds one.
    pub(crate) fn start(&mut self) -> io::Result<Option<u64>> {
        Ok(self.span()?.map(|(start, _)| start))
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

impl<T: DeserializeOwned> Iterator for Backwards<'_, T> {
    type Item = io::Result<T>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let (start, end) = match self.span() {
                Ok(span) => span?,
                Err(error) => return Some(Err(error)),
            };
            match self.read(start, end) {
                Ok(line) => {
                    if let Ok(entry) = JsonLine(&line).parse() {
                        return Some(Ok(entry));
                    }
                }
                Err(error) => return Some(Err(error)),
            }
        }
    }
}
