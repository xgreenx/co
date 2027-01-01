//! Reads the log's files as the mailroom opens: threads beside each other check and parse the lines, a batch of them at
//! a time, and the caller folds them in the order logged.

use std::{
    fs::File,
    io::{
        BufRead as _,
        BufReader,
    },
    panic,
    sync::mpsc::{
        self,
        Receiver,
        SyncSender,
    },
    thread,
};

use co_github::Work;
use sha2::{
    Digest as _,
    Sha256,
};

use super::{
    Chain,
    LineAt,
    LogFile,
    MailroomError,
    Part,
};
use crate::messages::record::Record;

/// How many threads parse. To check and parse a line takes about three times as long as to fold it, which one thread
/// does.
const PARSERS: usize = 4;
/// From how many bytes on a batch is full.
const BATCH: usize = 1 << 18;
/// How many batches wait for a parser, and how many parsed ones of it for the fold.
const AHEAD: usize = 2;

/// Whole lines that follow each other.
struct Batch {
    bytes: Vec<u8>,
    /// Where the first of them begins in the file.
    start: u64,
    /// Its number, from 1.
    number: usize,
    /// The chain that the line before them carries. That line's own batch checks it.
    before: Chain,
}

/// What a line holds.
pub(crate) enum Parsed {
    /// A record, which for an imported line is the one that it keeps.
    Known(Box<Record>, LineAt),
    /// One of a kind that this co does not know.
    Unknown(String),
}

/// A file as it was read to its end.
pub(crate) struct Whole {
    /// How long it is in whole lines.
    pub end: u64,
    /// How many those are.
    pub lines: usize,
    /// The chain that the last of them carries.
    pub chain: Chain,
    /// What stands behind the last line's end.
    pub torn: Vec<u8>,
    /// The SHA-256 of a history.
    pub hash: Sha256,
}

impl LogFile {
    /// Runs `fold` on what each line of this file, the log's `part`, holds, in their order, but for a history's blank
    /// lines. The first line that is not as it has to be, or that `fold` refuses, ends it with its error.
    pub(crate) fn parsed(
        &self,
        part: Part,
        mut fold: impl FnMut(Parsed) -> Result<(), MailroomError>,
    ) -> Result<Whole, MailroomError> {
        thread::scope(|scope| {
            let mut given = Vec::with_capacity(PARSERS);
            let mut lanes = Vec::with_capacity(PARSERS);
            for _ in 0..PARSERS {
                let (give, batches) = mpsc::sync_channel::<Batch>(AHEAD);
                let (tell, lane) = mpsc::sync_channel(AHEAD);
                scope.spawn(move || self.parses(part, &batches, &tell));
                given.push(give);
                lanes.push(lane);
            }
            let reader = scope.spawn(move || {
                Work::of_this_thread();
                self.batches(part, &given)
            });
            // The batches go round the lanes, so the first lane without one is past the last.
            for lane in lanes.iter().cycle() {
                let Ok(batch) = lane.recv() else { break };
                for line in batch {
                    fold(line?)?;
                }
            }
            // A parser that panicked ends the fold early: the others then stop too, or the reader waits for them for good.
            drop(lanes);
            reader
                .join()
                .unwrap_or_else(|panicked| panic::resume_unwind(panicked))
        })
    }

    /// Tells what each of `batches` holds, until no more comes or nobody listens, as once the fold refused a line.
    fn parses(
        &self,
        part: Part,
        batches: &Receiver<Batch>,
        tell: &SyncSender<Vec<Result<Parsed, MailroomError>>>,
    ) {
        Work::of_this_thread();
        for batch in batches {
            if tell.send(self.parse(part, &batch)).is_err() {
                return;
            }
        }
    }

    /// Gives the file's lines to `lanes` in turn, a batch to each.
    fn batches(
        &self,
        part: Part,
        lanes: &[SyncSender<Batch>],
    ) -> Result<Whole, MailroomError> {
        let file = File::open(&self.path).map_err(self.error())?;
        let mut reader = BufReader::with_capacity(BATCH, file);
        let mut whole = Whole {
            end: 0,
            lines: 0,
            chain: Chain::START,
            torn: Vec::new(),
            hash: Sha256::new(),
        };
        for lane in lanes.iter().cycle() {
            let mut batch = Batch {
                bytes: Vec::with_capacity(BATCH + BATCH / 4),
                start: whole.end,
                number: whole.lines + 1,
                before: whole.chain,
            };
            let mut last = 0;
            while batch.bytes.len() < BATCH {
                let from = batch.bytes.len();
                let read = reader
                    .read_until(b'\n', &mut batch.bytes)
                    .map_err(self.error())?;
                if read == 0 {
                    break;
                }
                let ended = batch.bytes.ends_with(b"\n");
                if !ended && matches!(part, Part::Own) {
                    whole.torn = batch.bytes.split_off(from);
                    break;
                }
                last = from;
                whole.lines += 1;
            }
            if batch.bytes.is_empty() {
                break;
            }
            whole.end += batch.bytes.len() as u64;
            match part {
                Part::History => whole.hash.update(&batch.bytes),
                Part::Own => {
                    let line = &batch.bytes[last..];
                    let line = line.strip_suffix(b"\n").unwrap_or(line);
                    // A line that carries none is refused in its own batch, before the next one counts.
                    whole.chain =
                        Chain::carried(line).map_or(Chain::START, |(_, chain)| chain);
                }
            }
            if lane.send(batch).is_err() {
                break;
            }
        }
        Ok(whole)
    }

    /// What the lines of `batch` hold, up to the first that is not as it has to be.
    fn parse(&self, part: Part, batch: &Batch) -> Vec<Result<Parsed, MailroomError>> {
        let mut parsed = Vec::new();
        let (mut start, mut number, mut chain) =
            (batch.start, batch.number, batch.before);
        for line in batch.bytes.split_inclusive(|byte| *byte == b'\n') {
            let length = line.len() as u64;
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            let is_blank = matches!(part, Part::History) && line.trim_ascii().is_empty();
            if !is_blank {
                let held = match part {
                    Part::History => Ok(()),
                    Part::Own => chain
                        .follow(line)
                        .map(|next| chain = next)
                        .ok_or_else(|| self.broken(number)),
                };
                let at = LineAt::of(part, start, number, line);
                let held = held.and_then(|()| self.held(line, number, at));
                let is_refused = held.is_err();
                parsed.push(held);
                if is_refused {
                    break;
                }
            }
            start += length;
            number += 1;
        }
        parsed
    }

    /// What `line`, which stands `at` there in the log, holds.
    fn held(
        &self,
        line: &[u8],
        number: usize,
        at: LineAt,
    ) -> Result<Parsed, MailroomError> {
        // A record reads no key it does not know, the chain's among them.
        let record = self.record(line, number)?;
        if matches!(at.part, Part::History) {
            return Ok(match record {
                Record::Unknown => Parsed::Unknown(self.kind(line, number)?),
                record => Parsed::Known(Box::new(record), at),
            });
        }
        if number == 1 && !matches!(record, Record::Genesis(_)) {
            return Err(self.no_genesis());
        }
        Ok(match record {
            Record::Unknown => Parsed::Unknown(self.kind(line, number)?),
            Record::Imported(imported) => match self.imported(&imported, number)? {
                Record::Unknown => {
                    Parsed::Unknown(self.kind(imported.line.as_bytes(), number)?)
                }
                inner => Parsed::Known(Box::new(inner), at),
            },
            record => Parsed::Known(Box::new(record), at),
        })
    }
}
