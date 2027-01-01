//! A record as lines of a run's output, which is all that comes back from another machine.

use crate::ran::{
    RECORD,
    Record,
};
use base64::{
    DecodeError,
    Engine as _,
    engine::general_purpose::STANDARD,
};
use co_core::Sha;
use flate2::{
    Compression,
    read::GzDecoder,
    write::GzEncoder,
};
use sha2::{
    Digest as _,
    Sha256,
};
use std::{
    fmt,
    io::{
        self,
        Read as _,
        Write as _,
    },
};

/// How each line begins. The first one goes on with [`FIRST`], the form, the commit and the digest of all pieces, those after
/// it with a piece, and the last one with [`LAST`].
const BEGINS: &str = "co-recorder: ";
const FIRST: &str = "begins ";
const LAST: &str = "ends";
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
    /// Not all of its lines are there, or not as they were.
    #[error("the output does not hold the whole record")]
    Cut,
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
    /// It is that of another commit.
    #[error("the record is that of {0}")]
    Other(Sha),
}

/// What an output holds of a record, from its first line on.
struct Came<'o> {
    form: &'o str,
    digest: &'o str,
    text: String,
    is_whole: bool,
}

impl<'o> Came<'o> {
    /// The last one of `output`.
    fn last_of(output: &'o str) -> Option<Came<'o>> {
        let mut last: Option<Came<'o>> = None;
        for line in output.lines() {
            let Some(line) = line.trim().strip_prefix(BEGINS) else {
                continue;
            };
            if let Some(first) = line.strip_prefix(FIRST) {
                let (form, rest) = first.split_once(' ').unwrap_or((first, ""));
                last = Some(Came {
                    form,
                    digest: rest.rsplit(' ').next().unwrap_or_default(),
                    text: String::new(),
                    is_whole: false,
                });
            } else if let Some(last) = &mut last {
                match line == LAST {
                    true => last.is_whole = true,
                    false => last.text.push_str(line),
                }
            }
        }
        last
    }
}

impl fmt::Display for Sent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Sent(record) = self;
        let mut packed = GzEncoder::new(Vec::new(), Compression::best());
        let written = record.written().map_err(|_| fmt::Error)?;
        packed.write_all(&written).map_err(|_| fmt::Error)?;
        let text = STANDARD.encode(packed.finish().map_err(|_| fmt::Error)?);
        let digest = hex::encode(Sha256::digest(&text));
        writeln!(f, "{BEGINS}{FIRST}{RECORD} {} {digest}", record.commit)?;
        for piece in text.as_bytes().chunks(PIECE) {
            // Base64 has letters of one byte alone.
            let piece = str::from_utf8(piece).map_err(|_| fmt::Error)?;
            writeln!(f, "{BEGINS}{piece}")?;
        }
        writeln!(f, "{BEGINS}{LAST}")
    }
}

impl Record {
    /// The record of `commit` that `output`, that of the run which made it, holds as its last lines; none where it holds
    /// none, or one of another form.
    pub fn in_output(output: &str, commit: &Sha) -> Result<Option<Record>, SentError> {
        let Some(came) = Came::last_of(output) else {
            return Ok(None);
        };
        if came.form != RECORD.to_string() {
            return Ok(None);
        }
        let digest = hex::encode(Sha256::digest(&came.text));
        if !came.is_whole || came.digest != digest {
            return Err(SentError::Cut);
        }
        let packed = STANDARD.decode(came.text)?;
        let mut bytes = Vec::new();
        let mut unpacked = GzDecoder::new(packed.as_slice()).take(MOST + 1);
        unpacked.read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MOST {
            return Err(SentError::Large);
        }
        let record = Record::read(&bytes)?;
        match record {
            Some(record) if record.commit != *commit => {
                Err(SentError::Other(record.commit))
            }
            record => Ok(record),
        }
    }
}
