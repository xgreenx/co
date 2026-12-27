//! The cut markers a transcript holds since co began reading them, and its lines that may be one and do not parse.

use std::{
    fs::File,
    io,
    time::SystemTime,
};

use co_core::IfThere as _;
use memchr::memmem;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    place::{
        Forward,
        Place,
    },
    prompt::{
        Cut,
        Said,
        Unparsed,
    },
    transcript::Transcript,
};

/// The text every cut marker begins with; a line without it is no marker.
const MARKER: &[u8] = b"[Request interrupted by user";

/// A cut marker, or a line that may be one and does not parse, which stands as a stop until a lift after it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mark {
    /// A marker.
    Cut(Cut),
    /// A line that may be a marker and does not parse.
    Unparsed(Unparsed),
}

impl Mark {
    /// When it was written.
    pub fn at(&self) -> SystemTime {
        match self {
            Self::Cut(cut) => cut.at,
            Self::Unparsed(unparsed) => unparsed.at,
        }
    }

    /// Whether two marks are one: a marker by its id, as a restarted conversation copies it, and a line by where it
    /// starts.
    pub(crate) fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Cut(one), Self::Cut(other)) => one.uuid == other.uuid,
            (Self::Unparsed(one), Self::Unparsed(other)) => {
                one.path == other.path && one.offset == other.offset
            }
            _ => false,
        }
    }

    /// The mark a line is, when it may be one and its entry is from SINCE on.
    fn of(line: &[u8], co: &str, transcript: &Transcript, start: u64) -> Option<Self> {
        if memmem::find(line, MARKER).is_none() || !Said::may_be(line) {
            return None;
        }
        let since = Transcript::since();
        match Said::of(line, co, transcript.path(), start) {
            Ok(Some(Said::Cut(cut))) if cut.at >= since => Some(Self::Cut(cut)),
            Ok(_) => None,
            Err(unparsed) if unparsed.own.is_none_or(|own| own >= since) => {
                Some(Self::Unparsed(unparsed))
            }
            Err(_) => None,
        }
    }
}

/// What the reads of a transcript's marks have seen: the place past its last whole line, and the marks of the whole
/// lines before it. A read from it takes only the lines appended since.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    /// Past the last whole line read; none before a read, or for a transcript removed or not written since SINCE.
    pub place: Option<Place>,
    /// The marks of the whole lines before the place, in their order.
    pub marks: Vec<Mark>,
}

/// One read of a transcript's marks: what it has seen, the mark its unfinished last line is, and how many bytes it
/// read.
#[derive(Clone, Serialize, Deserialize)]
pub struct Marked {
    /// The whole lines' marks, and the place to read from next.
    pub seen: Seen,
    /// The mark of the unfinished last line, which the next read reads again once it ends.
    pub tail: Option<Mark>,
    /// The bytes this read took from the transcript.
    pub read: u64,
}

impl Marked {
    /// The marks in the transcript's order, its unfinished last line's last.
    pub fn marks(&self) -> impl Iterator<Item = &Mark> {
        self.seen.marks.iter().chain(&self.tail)
    }
}

impl Transcript {
    /// The marks since SINCE, read past `prior`'s place and added to its marks, or read whole when there is none or
    /// it no longer holds: the file was replaced, cut shorter or written anew before it. A transcript removed before
    /// the read, or last written before SINCE, holds none.
    pub fn seen(&self, co: &str, prior: Option<Seen>) -> io::Result<Marked> {
        let mut marked = Marked {
            seen: Seen::default(),
            tail: None,
            read: 0,
        };
        let Some(file) = File::open(self.path()).if_there()? else {
            return Ok(marked);
        };
        if file.metadata()?.modified()? < Transcript::since() {
            return Ok(marked);
        }
        // Unparsed lines are dated through the same open file, so one removed during the read still dates.
        let dating = file.try_clone()?;
        let prior = prior.unwrap_or_default();
        let mut lines = Forward::open(file, prior.place.as_ref())?;
        if lines.began() > 0 {
            marked.seen.marks = prior.marks;
        }
        while let Some(read) = lines.line()? {
            marked.read += read.line.len() as u64 + u64::from(read.whole);
            let Some(mut mark) = Mark::of(read.line, co, self, read.start) else {
                continue;
            };
            if let Mark::Unparsed(unparsed) = &mut mark {
                unparsed.date(&dating)?;
            }
            if read.whole {
                marked.seen.marks.push(mark);
            } else {
                marked.tail = Some(mark);
            }
        }
        marked.seen.place = Some(lines.place());
        Ok(marked)
    }
}
