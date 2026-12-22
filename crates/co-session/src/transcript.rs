//! A Claude Code session's transcript and what its last turn says.

use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use jiff::Timestamp;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

use crate::backwards::Backwards;
use crate::dates::Dates;
use crate::place::{Forward, Place};
use crate::prompt::{Prompted, Said, Unparsed};
use crate::session::SessionId;

/// The text a line marking a compaction holds: the context after it starts there.
const COMPACTED: [&[u8]; 1] = [br#""subtype":"compact_boundary""#];

/// What a read of a transcript's prompts found, in its order, its unfinished last line read too.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Prompts {
    /// The markers and prompts.
    pub said: Vec<Said>,
    /// The lines that may be a marker or a prompt and were not read.
    pub unparsed: Vec<Unparsed>,
    /// Where the read stopped, past the last whole line; the place it started from for a transcript removed before
    /// the read.
    pub place: Option<Place>,
}

/// A transcript's markers and prompts as read so far: those of its whole lines, with the place past them, and those
/// of its unfinished last line, which the next read reads again.
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Heard {
    pub(crate) whole: Prompts,
    pub(crate) tail: Prompts,
}

impl Heard {
    /// The markers and prompts in the transcript's order.
    pub(crate) fn said(&self) -> impl Iterator<Item = &Said> {
        self.whole.said.iter().chain(&self.tail.said)
    }

    /// The lines that may be a marker or a prompt and were not read, in the transcript's order.
    pub(crate) fn unparsed(&self) -> impl Iterator<Item = &Unparsed> {
        self.whole.unparsed.iter().chain(&self.tail.unparsed)
    }
}

impl Prompts {
    /// What a person typed: the prompts with words.
    pub fn typed(&self) -> impl Iterator<Item = &Prompted> {
        self.said.iter().filter_map(|said| match said {
            Said::Prompted(prompted) if !prompted.words.is_empty() => Some(prompted),
            _ => None,
        })
    }
}

/// A Claude Code session's transcript: one JSON entry per line, appended as the session runs.
pub struct Transcript {
    path: PathBuf,
}

impl Transcript {
    /// When co began reading transcripts for cuts: no marker, conversation or unparsed line before it counts.
    pub(crate) const SINCE: Timestamp = Timestamp::constant(1_795_615_200, 0);

    /// When co began reading transcripts for cuts, as a system time: no marker, conversation or unparsed line before
    /// it counts.
    pub fn since() -> SystemTime {
        SystemTime::from(Self::SINCE)
    }

    /// A session's transcript under Claude Code's projects folder, `<projects>/<project>/<id>.jsonl`; none when no
    /// project holds one.
    pub fn of_session(projects: &Path, id: &SessionId) -> io::Result<Option<Self>> {
        let folders = match fs::read_dir(projects) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            folders => folders?,
        };
        let name = id.file_name();
        for folder in folders {
            let path = folder?.path().join(&name);
            if path.is_file() {
                return Ok(Some(Self { path }));
            }
        }
        Ok(None)
    }

    /// A time a transcript writes, such as `2026-12-17T10:33:00.123Z`.
    pub(crate) fn time(text: &str) -> Option<SystemTime> {
        text.parse::<Timestamp>().ok().map(SystemTime::from)
    }

    /// The transcript at a path.
    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    /// Where the transcript is.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Where the context that holds `since` starts: the last compaction before the first line dated at or after
    /// `since`, else the transcript's start. With no line dated so late, the context the transcript ends in.
    pub fn context(&self, since: Timestamp) -> io::Result<u64> {
        let file = File::open(&self.path)?;
        let first = Dates::of(file.try_clone()?)?.first_from(since)?;
        let compacted = Backwards::<IgnoredAny>::before(file, first, &COMPACTED)?.start()?;
        Ok(compacted.unwrap_or(0))
    }

    /// The markers and prompts past `after`, or all of them when `after` is none or no longer holds: the file was
    /// replaced, cut shorter or written anew before it. `co` is the path of the `co` command a summons names. A
    /// transcript removed before the read holds none.
    pub fn prompted(&self, co: &str, after: Option<&Place>) -> io::Result<Prompts> {
        let kept = after.map(|place| Heard {
            whole: Prompts {
                place: Some(place.clone()),
                ..Prompts::default()
            },
            tail: Prompts::default(),
        });
        let Heard { mut whole, tail } = self.heard(co, kept)?;
        whole.said.extend(tail.said);
        whole.unparsed.extend(tail.unparsed);
        Ok(whole)
    }

    /// The markers and prompts `kept` holds and those of the lines past its place, or all of them when it no longer
    /// holds; none of a transcript removed before the read, which keeps the kept place.
    pub(crate) fn heard(&self, co: &str, kept: Option<Heard>) -> io::Result<Heard> {
        let kept = kept.unwrap_or_default();
        let file = match File::open(&self.path) {
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(Heard {
                    whole: Prompts {
                        place: kept.whole.place,
                        ..Prompts::default()
                    },
                    tail: Prompts::default(),
                });
            }
            file => file?,
        };
        // Unparsed lines are dated through the same open file, so one removed during the read still dates.
        let dating = file.try_clone()?;
        let mut lines = Forward::open(file, kept.whole.place.as_ref())?;
        let mut heard = Heard {
            whole: if lines.began() > 0 {
                kept.whole
            } else {
                Prompts::default()
            },
            tail: Prompts::default(),
        };
        while let Some(read) = lines.line()? {
            if !Said::may_be(read.line) {
                continue;
            }
            let into = if read.whole { &mut heard.whole } else { &mut heard.tail };
            match Said::of(read.line, co, &self.path, read.start) {
                Ok(Some(said)) => into.said.push(said),
                Ok(None) => {}
                Err(mut unparsed) => {
                    unparsed.date(&dating)?;
                    into.unparsed.push(unparsed);
                }
            }
        }
        heard.whole.place = Some(lines.place());
        Ok(heard)
    }
}
