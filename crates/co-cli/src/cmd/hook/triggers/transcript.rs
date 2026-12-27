//! The events of a transcript's lines, for a replay of the rules.

use std::{
    io::{
        self,
        BufRead,
    },
    ops::Range,
};

use crate::cmd::hook::triggers::{
    entry::Lines,
    event::Event,
};

/// A transcript's lines from the first one wanted, read one entry at a time.
pub(crate) struct Transcript<R> {
    /// The transcript.
    transcript: Lines<R>,
    /// The lines wanted.
    lines: Range<usize>,
    /// The model's last words since the last prompt, with their line.
    said: Option<(usize, String)>,
}

impl<R: BufRead> Transcript<R> {
    /// The transcript `reader`, from its line `lines.start` until `lines.end`.
    pub(crate) fn new(reader: R, lines: Range<usize>) -> Transcript<R> {
        Transcript {
            transcript: Lines::of(reader),
            lines,
            said: None,
        }
    }

    /// The events of the next wanted line, none for a line that is no entry; `None` past the last line wanted.
    pub(crate) fn next_entry(&mut self) -> io::Result<Option<Vec<Event>>> {
        loop {
            let line = self.transcript.read;
            if line >= self.lines.end || !self.transcript.step()? {
                return Ok(None);
            }
            if line < self.lines.start {
                continue;
            }
            let entry = self.transcript.entry();
            let events = entry.map(|entry| {
                entry.events(line, &mut self.transcript.pending, &mut self.said)
            });
            return Ok(Some(events.unwrap_or_default()));
        }
    }
}
