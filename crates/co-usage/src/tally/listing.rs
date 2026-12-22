//! One listing of the logs under the places: each log a regular file, and the folders and files the listing could not
//! read, whose logs stand as last read.

use std::collections::HashMap;
use std::fs::{self, Metadata};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use jiff::Timestamp;

use super::Places;
use crate::live::{Launcher, Meta};
use crate::log::{AgentFiles, Kind};

/// The errors a listing reads as a folder or file that is not there: its logs are gone.
const ABSENT: [ErrorKind; 2] = [ErrorKind::NotFound, ErrorKind::NotADirectory];

/// A log the listing found.
pub struct Found {
    /// The log.
    pub path: PathBuf,
    /// Its kind.
    pub kind: Kind,
    /// Its length.
    pub size: u64,
    /// When it last changed; none where the system keeps no time.
    pub changed: Option<Timestamp>,
}

/// A file's last change, which orders and dates the logs.
trait Changed {
    /// When it last changed; none where the system keeps no such time.
    fn changed(&self) -> Option<Timestamp>;
}

impl Changed for Metadata {
    fn changed(&self) -> Option<Timestamp> {
        Timestamp::try_from(self.modified().ok()?).ok()
    }
}

/// What a listed path's name says.
trait Name {
    /// Whether its name ends with `suffix`.
    fn ends_in(&self, suffix: &str) -> bool;
    /// Whether its name starts with `prefix`.
    fn starts_in(&self, prefix: &str) -> bool;
}

impl Name for Path {
    fn ends_in(&self, suffix: &str) -> bool {
        self.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(suffix))
    }

    fn starts_in(&self, prefix: &str) -> bool {
        self.file_name()
            .is_some_and(|name| name.as_encoded_bytes().starts_with(prefix.as_bytes()))
    }
}

/// One listing of the logs: those found, the subagents' meta files by session name, and the folders and files it could
/// not read, whose logs stand as last read.
#[derive(Default)]
pub struct Listing {
    /// The logs found.
    pub found: Vec<Found>,
    /// The subagents' meta files, by their session's name.
    pub metas: HashMap<String, Vec<Meta>>,
    /// The folders and files it could not read.
    pub unread: Vec<PathBuf>,
}

impl Listing {
    /// Every log under `places`, and the subagents' meta files by session name.
    pub fn of(places: &Places) -> Listing {
        let mut listing = Listing::default();
        for project in listing.entries(&places.projects) {
            for entry in listing.entries(&project) {
                if entry.ends_in(".jsonl") {
                    listing.log(entry, Kind::Session);
                    continue;
                }
                let Some(session) = entry.file_name().and_then(|name| name.to_str()).map(str::to_owned) else {
                    continue;
                };
                for file in listing.entries(&entry.join("subagents")) {
                    if file.ends_in(".meta.json") {
                        let transcript = AgentFiles::of_meta(&file).transcript;
                        let at = fs::metadata(&transcript).or_else(|_| fs::metadata(&file));
                        if let Ok(meta) = at {
                            listing.metas.entry(session.clone()).or_default().push(Meta {
                                path: file,
                                changed: meta.changed(),
                            });
                        }
                    } else if file.ends_in(".jsonl") {
                        listing.log(file, Kind::Agent);
                    }
                }
            }
        }
        for folder in listing.entries(&places.harness) {
            let launcher = Launcher::at(folder);
            listing.log(launcher.spends(), Kind::Spends);
            for session in listing.entries(&launcher.sessions()) {
                for run in listing.entries(&session) {
                    if !run.starts_in("session_") {
                        continue;
                    }
                    for agent in listing.entries(&run.join("agents")) {
                        listing.log(agent.join("wire.jsonl"), Kind::Wire);
                    }
                }
            }
        }
        for log in listing.entries(places.jobs.folder()) {
            if log.ends_in(".jsonl") {
                listing.log(log, Kind::Jobs);
            }
        }
        listing
    }

    /// The entries of `folder` whose names do not start with a dot, sorted; none for a folder that is not there. A
    /// folder that fails to list is noted unread, with the entries listed before the failure.
    fn entries(&mut self, folder: &Path) -> Vec<PathBuf> {
        let listed = match fs::read_dir(folder) {
            Ok(listed) => listed,
            Err(error) => {
                self.miss(folder, &error);
                return Vec::new();
            }
        };
        let mut found = Vec::new();
        for entry in listed {
            match entry {
                Ok(entry) => {
                    if !entry.file_name().as_encoded_bytes().starts_with(b".") {
                        found.push(entry.path());
                    }
                }
                Err(error) => {
                    self.miss(folder, &error);
                    break;
                }
            }
        }
        found.sort();
        found
    }

    /// Notes `path` as a log of `kind` when it is a regular file: a member's sandbox can leave a link, a FIFO or
    /// nothing under a log's name.
    fn log(&mut self, path: PathBuf, kind: Kind) {
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => self.found.push(Found {
                path,
                kind,
                size: meta.len(),
                changed: meta.changed(),
            }),
            Ok(_) => {}
            Err(error) => self.miss(&path, &error),
        }
    }

    /// Notes `path` unread, unless `error` says it is not there.
    fn miss(&mut self, path: &Path, error: &io::Error) {
        if ABSENT.contains(&error.kind()) {
            return;
        }
        tracing::warn!(path = %path.display(), %error, "co usage: not listed; its logs count as last read");
        self.unread.push(path.to_owned());
    }

    /// Whether `path` is, or lies under, a folder or file it could not read.
    pub fn missed(&self, path: &Path) -> bool {
        self.unread.iter().any(|unread| path.starts_with(unread))
    }
}
