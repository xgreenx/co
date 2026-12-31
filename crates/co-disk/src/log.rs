//! What the runs did: a file of JSON lines, each on the disk before the step it names.

use std::{
    collections::BTreeMap,
    fs::{
        self,
        File,
    },
    io::{
        self,
        Write as _,
    },
    path::PathBuf,
};

use co_core::{
    At,
    IfThere as _,
    MemberName,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::look::{
    KindName,
    Stay,
};
use co_docker::GaveBack;

/// The file.
pub struct RunLog {
    path: PathBuf,
}

/// A step of a run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Record {
    /// A run began.
    Began {
        /// When.
        at: At,
        /// The disk's free bytes then.
        free: u64,
        /// Whether no press asked for it; an older line is of a press.
        #[serde(default)]
        by_itself: bool,
        /// The member who asked for it; none for a press and for a run by itself.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        asked_by: Option<MemberName>,
        /// Missing folders named in keep when the run began.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        lost: Vec<PathBuf>,
    },
    /// What is about to be moved aside.
    Takes(Take),
    /// A folder that was moved aside is deleted.
    Went {
        /// The folder.
        aside: PathBuf,
        /// The bytes it held.
        bytes: u64,
    },
    /// An image is about to be removed.
    Removes {
        /// Its name.
        image: String,
    },
    /// It is removed.
    Removed {
        /// Its name.
        image: String,
        /// The bytes Docker named for it.
        bytes: u64,
    },
    /// A thing the owner chose stays.
    Stays {
        /// Its kind.
        kind: KindName,
        /// Its name, and why.
        stay: Stay,
    },
    /// What Docker gave back to the machine once all had gone.
    Docker(GaveBack),
    /// The run ended.
    Ended {
        /// When.
        at: At,
        /// The disk's free bytes then.
        free: u64,
    },
}

/// What goes of a thing, and the folder it is moved to first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Take {
    /// The thing's kind.
    pub kind: KindName,
    /// Its path from the home on.
    pub name: String,
    /// The folder that takes `paths`.
    pub aside: PathBuf,
    /// The disk that folder stands on.
    pub dev: u64,
    /// Its number there.
    pub ino: u64,
    /// What goes.
    pub paths: Vec<PathBuf>,
}

/// What a run did so far.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ran {
    /// When it began.
    pub began: At,
    /// Whether no press asked for it. The page does not say so.
    #[serde(skip)]
    pub by_itself: bool,
    /// The member who asked for it; none for a press and for a run by itself. The page does not say so.
    #[serde(skip)]
    pub asked_by: Option<MemberName>,
    /// Missing folders named in keep when the run began.
    #[serde(skip)]
    pub lost: Vec<PathBuf>,
    /// When it ended; none while it goes on, or for one that died.
    pub ended: Option<At>,
    /// The disk's free bytes before.
    pub free_before: u64,
    /// The disk's free bytes after.
    pub free_after: Option<u64>,
    /// What went.
    pub went: Vec<Gone>,
    /// What the owner chose and stayed.
    pub stays: Vec<Kept>,
    /// What Docker gave back to the machine; none where the run ended before that.
    pub docker: Option<GaveBack>,
}

/// What went of one kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gone {
    /// The kind.
    pub kind: KindName,
    /// How many things.
    pub things: usize,
    /// The bytes they held.
    pub bytes: u64,
}

/// A thing that stayed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// Its kind.
    pub kind: KindName,
    /// Its name, and why.
    #[serde(flatten)]
    pub stay: Stay,
}

impl RunLog {
    /// Its name in the folder of the daemon's records.
    pub const FILE: &'static str = "disk-runs.jsonl";

    /// The log at `path`, whose folder is there. It may not be there yet.
    pub fn at(path: PathBuf) -> RunLog {
        RunLog { path }
    }

    /// Writes `record`, and answers once the disk holds it. It starts a line of its own, also after one that a death
    /// left without its end.
    pub(crate) fn add(&self, record: &Record) -> io::Result<()> {
        let line = format!("\n{}\n", serde_json::to_string(record)?);
        let mut file = File::options().create(true).append(true).open(&self.path)?;
        file.write_all(line.as_bytes())?;
        file.sync_all()
    }

    /// All that is written. A line that does not read is of a step that never began, so nothing goes by it.
    fn records(&self) -> io::Result<Vec<Record>> {
        let Some(text) = fs::read_to_string(&self.path).if_there()? else {
            return Ok(Vec::new());
        };
        let lines = text.lines().filter(|line| !line.is_empty());
        let read = lines.filter_map(|line| {
            serde_json::from_str(line)
                .inspect_err(|error| tracing::warn!(%error, "co disk: a line of the runs' log does not read"))
                .ok()
        });
        Ok(read.collect())
    }

    /// What was moved aside and is not deleted yet.
    pub(crate) fn unfinished(&self) -> io::Result<Vec<Take>> {
        let mut takes = BTreeMap::new();
        for record in self.records()? {
            match record {
                Record::Takes(take) => {
                    takes.insert(take.aside.clone(), take);
                }
                Record::Went { aside, .. } => {
                    takes.remove(&aside);
                }
                // A removal is Docker's own: it is whole or did not happen.
                Record::Began { .. }
                | Record::Removes { .. }
                | Record::Removed { .. }
                | Record::Stays { .. }
                | Record::Docker(_)
                | Record::Ended { .. } => {}
            }
        }
        Ok(takes.into_values().collect())
    }

    /// Whether an earlier run moved something aside that is not deleted yet.
    pub fn is_unfinished(&self) -> io::Result<bool> {
        Ok(!self.unfinished()?.is_empty())
    }

    /// The last run; none before the first.
    pub fn last(&self) -> io::Result<Option<Ran>> {
        Ok(self.runs()?.pop())
    }

    /// The runs, the oldest first.
    pub fn runs(&self) -> io::Result<Vec<Ran>> {
        let mut runs: Vec<Ran> = Vec::new();
        let mut takes = BTreeMap::new();
        for record in self.records()? {
            if let Record::Began {
                at,
                free,
                by_itself,
                asked_by,
                lost,
            } = record
            {
                runs.push(Ran {
                    began: at,
                    by_itself,
                    asked_by,
                    lost,
                    ended: None,
                    free_before: free,
                    free_after: None,
                    went: Vec::new(),
                    stays: Vec::new(),
                    docker: None,
                });
                continue;
            }
            let Some(ran) = runs.last_mut() else {
                continue;
            };
            match record {
                Record::Began { .. } | Record::Removes { .. } => {}
                Record::Removed { bytes, .. } => ran.count(KindName::Images, bytes),
                Record::Takes(take) => {
                    takes.insert(take.aside, take.kind);
                }
                Record::Went { aside, bytes } => {
                    if let Some(kind) = takes.remove(&aside) {
                        ran.count(kind, bytes);
                    }
                }
                Record::Stays { kind, stay } => ran.stays.push(Kept { kind, stay }),
                Record::Docker(gave) => ran.docker = Some(gave),
                Record::Ended { at, free } => {
                    (ran.ended, ran.free_after) = (Some(at), Some(free))
                }
            }
        }
        Ok(runs)
    }
}

impl Ran {
    fn count(&mut self, kind: KindName, bytes: u64) {
        match self.went.iter_mut().find(|gone| gone.kind == kind) {
            Some(gone) => {
                (gone.things, gone.bytes) = (gone.things + 1, gone.bytes + bytes)
            }
            None => self.went.push(Gone {
                kind,
                things: 1,
                bytes,
            }),
        }
    }
}
