//! A record as lines of a run's output, which is all that comes back from another machine.

use crate::ran::Record;
use base64::{
    DecodeError,
    Engine as _,
    engine::general_purpose::STANDARD,
};
use flate2::{
    Compression,
    read::GzDecoder,
    write::GzEncoder,
};
use std::{
    fmt,
    io::{
        self,
        Read as _,
        Write as _,
    },
};

/// How each line begins; its number and how many there are follow, then its piece.
const BEGINS: &str = "co-recorder: record ";
/// The letters of a piece: a run's output is cut at lines of 20,000.
const PIECE: usize = 12_000;
/// The most bytes that a record may unpack to: one of 7,300 tests has 7.3 MB.
const MOST: u64 = 128 * 1024 * 1024;

/// A record that is written as lines.
#[derive(Clone, Copy, Debug)]
pub struct Sent<'r>(pub &'r Record);

/// Why the lines of an output give no record.
#[derive(Debug, thiserror::Error)]
pub enum SentError {
    /// Some of its lines are not there.
    #[error("the output holds {held} of the {all} lines of its record")]
    Cut {
        /// The lines that follow each other from the first one.
        held: usize,
        /// How many there are.
        all: usize,
    },
    /// The text of the lines does not read.
    #[error(transparent)]
    Text(#[from] DecodeError),
    /// What they hold does not unpack.
    #[error(transparent)]
    Packed(#[from] io::Error),
    /// It is too large.
    #[error("the record is larger than {MOST} bytes")]
    Large,
    /// It is no record.
    #[error(transparent)]
    Record(#[from] serde_json::Error),
}

impl fmt::Display for Sent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Sent(record) = self;
        let mut packed = GzEncoder::new(Vec::new(), Compression::best());
        let written = record.written().map_err(|_| fmt::Error)?;
        packed.write_all(&written).map_err(|_| fmt::Error)?;
        let text = STANDARD.encode(packed.finish().map_err(|_| fmt::Error)?);
        let all = text.len().div_ceil(PIECE);
        // Base64 has letters of one byte alone.
        for (number, piece) in (1..).zip(text.as_bytes().chunks(PIECE)) {
            let piece = str::from_utf8(piece).map_err(|_| fmt::Error)?;
            writeln!(f, "{BEGINS}{number}/{all} {piece}")?;
        }
        Ok(())
    }
}

impl Record {
    /// The last record that `output` holds as lines; none where it has none, or one of another form.
    pub fn in_output(output: &str) -> Result<Option<Record>, SentError> {
        let mut text = String::new();
        let (mut held, mut all) = (0_usize, 0_usize);
        for line in output.lines() {
            let Some(line) = line.trim().strip_prefix(BEGINS) else {
                continue;
            };
            let Some((place, piece)) = line.split_once(' ') else {
                continue;
            };
            let place = place.split_once('/').and_then(|(number, all)| {
                Some((number.parse::<usize>().ok()?, all.parse::<usize>().ok()?))
            });
            let Some((number, of)) = place else {
                continue;
            };
            if number == 1 {
                text.clear();
                held = 0;
            }
            all = of;
            if number == held + 1 {
                text.push_str(piece);
                held = number;
            }
        }
        if held != all {
            return Err(SentError::Cut { held, all });
        }
        if all == 0 {
            return Ok(None);
        }
        let packed = STANDARD.decode(text)?;
        let mut bytes = Vec::new();
        let mut unpacked = GzDecoder::new(packed.as_slice()).take(MOST + 1);
        unpacked.read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MOST {
            return Err(SentError::Large);
        }
        Ok(Record::read(&bytes)?)
    }
}
