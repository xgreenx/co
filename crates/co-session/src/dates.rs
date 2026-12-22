//! A transcript's lines by their times, read from any offset.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};

use jiff::Timestamp;

use crate::loose::JsonLine;
use crate::prompt::Dated;

/// A transcript's lines, read from wherever a search lands, with one buffer for every line.
pub(crate) struct Dates {
    lines: BufReader<File>,
    len: u64,
    buffer: Vec<u8>,
}

impl Dates {
    /// The lines of the transcript `file`, as long as it is now.
    pub(crate) fn of(file: File) -> io::Result<Dates> {
        let len = file.metadata()?.len();
        Ok(Dates {
            lines: BufReader::new(file),
            len,
            buffer: Vec::new(),
        })
    }

    /// Where the first line dated at or after `since` starts, found by bisection, as Claude Code appends lines in
    /// time order; the transcript's length when none is. A line with no time, or one that does not parse, is passed
    /// over.
    pub(crate) fn first_from(&mut self, since: Timestamp) -> io::Result<u64> {
        let (mut low, mut high, mut first) = (0, self.len, self.len);
        while low < high {
            let middle = low + (high - low) / 2;
            match self.dated_from(middle)? {
                Some((start, _, at)) if at >= since => {
                    first = start;
                    high = middle;
                }
                Some((_, end, _)) => low = end,
                None => high = middle,
            }
        }
        Ok(first)
    }

    /// The first dated line that starts at or after `offset`: where it starts, where the next line starts, and its
    /// time.
    fn dated_from(&mut self, offset: u64) -> io::Result<Option<(u64, u64, Timestamp)>> {
        let mut at = offset.saturating_sub(1);
        self.lines.seek(SeekFrom::Start(at))?;
        if offset > 0 {
            // The rest of the line that holds the byte before `offset`: only its newline when a line starts there.
            at += self.lines.skip_until(b'\n')? as u64;
        }
        loop {
            self.buffer.clear();
            let read = self.lines.read_until(b'\n', &mut self.buffer)? as u64;
            if read == 0 {
                return Ok(None);
            }
            let start = at;
            at += read;
            let time = JsonLine(&self.buffer)
                .parse::<Dated>()
                .ok()
                .and_then(|dated| dated.timestamp?.parse::<Timestamp>().ok());
            if let Some(time) = time {
                return Ok(Some((start, at, time)));
            }
        }
    }
}
