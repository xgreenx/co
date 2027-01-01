//! A Claude Code session's transcript and what its last turn says.

use std::{
    fs::{
        self,
        File,
    },
    io::{
        self,
        BufRead as _,
        BufReader,
    },
    path::{
        Path,
        PathBuf,
    },
    time::SystemTime,
};

use co_core::IfThere as _;
use jiff::Timestamp;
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
        Prompted,
        Said,
        Unparsed,
    },
    session::{
        SessionId,
        Thread,
    },
};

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

/// A transcript line's working folder.
#[derive(Deserialize)]
struct Cwd {
    cwd: Option<String>,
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
        let Some(folders) = fs::read_dir(projects).if_there()? else {
            return Ok(None);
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

    /// That of `thread` in this session: a subagent's is a file of its own. None for a subagent whose id is no plain name.
    pub fn of_thread(self, thread: &Thread) -> Option<Self> {
        let Thread::Sub(id) = thread else {
            return Some(self);
        };
        let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        (!id.is_empty() && id.chars().all(is_plain)).then(|| Self {
            path: self
                .path
                .with_extension("")
                .join("subagents")
                .join(format!("agent-{id}.jsonl")),
        })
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

    /// The first folder that it names: the one its session began in.
    pub fn folder(&self) -> io::Result<Option<String>> {
        for line in BufReader::new(File::open(&self.path)?).lines() {
            let line = line?;
            if !line.contains("\"cwd\":") {
                continue;
            }
            if let Ok(Cwd { cwd: Some(cwd) }) = serde_json::from_str(&line) {
                return Ok(Some(cwd));
            }
        }
        Ok(None)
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
        let Some(file) = File::open(&self.path).if_there()? else {
            return Ok(Heard {
                whole: Prompts {
                    place: kept.whole.place,
                    ..Prompts::default()
                },
                tail: Prompts::default(),
            });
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
            let into = if read.whole {
                &mut heard.whole
            } else {
                &mut heard.tail
            };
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
