//! One listing of the logs under the places: each log a regular file, and the folders and files the listing could not
//! read, whose logs stand as last read.

use std::{
    collections::{
        HashMap,
        HashSet,
    },
    fs,
    io::{
        self,
        ErrorKind,
    },
    mem,
    os::unix::fs::MetadataExt as _,
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
};

use co_core::LastChange as _;
use co_store::action::UNNAMED;
use jiff::{
    SignedDuration,
    Timestamp,
};

use super::Places;
use crate::{
    live::{
        Launcher,
        Meta,
    },
    log::{
        AgentFiles,
        Kind,
    },
};

/// The errors a listing reads as a folder or file that is not there: its logs are gone.
const ABSENT: [ErrorKind; 2] = [ErrorKind::NotFound, ErrorKind::NotADirectory];

/// How long a folder stands unchanged before its entries are kept: a file made in the same tick of the disk's clock as
/// the listing leaves no newer time.
const SETTLED: SignedDuration = SignedDuration::from_secs(2);

/// The entries of each folder at the last listing, given again while the folder stands as it did. Only the folders the
/// last listing asked for are kept.
#[derive(Default)]
pub(crate) struct Folders(HashMap<PathBuf, Folder>);

/// A folder as it was listed.
struct Folder {
    stands: Stands,
    entries: Arc<[PathBuf]>,
}

/// Which folder it is, and when its entries or its rights last changed.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stands {
    folder: (u64, u64),
    changed: Timestamp,
}

impl Stands {
    /// How `folder` stands; none where its state does not read, so that listing it says why.
    fn of(folder: &Path) -> Option<Stands> {
        let meta = fs::metadata(folder).ok()?;
        let changed =
            Timestamp::new(meta.ctime(), i32::try_from(meta.ctime_nsec()).ok()?).ok()?;
        Some(Stands {
            folder: (meta.dev(), meta.ino()),
            changed,
        })
    }
}

/// A log the listing found.
pub(crate) struct Found {
    /// The log.
    pub path: PathBuf,
    /// Its kind.
    pub kind: Kind,
    /// Its length.
    pub size: u64,
    /// Its inode.
    pub file: u64,
    /// When it last changed; none where the system keeps no time.
    pub changed: Option<Timestamp>,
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
pub(crate) struct Listing {
    /// The logs found.
    pub found: Vec<Found>,
    /// What the disk knows each of them by.
    files: HashSet<u64>,
    /// The subagents' meta files, by their session's name.
    pub metas: HashMap<String, Vec<Meta>>,
    /// The folders and files it could not read.
    pub unread: Vec<PathBuf>,
    /// The folders as the listing before left them.
    before: Folders,
    /// The folders it listed.
    listed: Folders,
    /// Of how many folders it read the entries, not kept from the listing before.
    pub read: usize,
    /// The moment it began.
    at: Timestamp,
}

impl Listing {
    /// Every log under `places`, and the subagents' meta files by session name. `folders` holds what the listing before
    /// kept, and then what this one, begun `at`, does.
    pub(crate) fn of(places: &Places, folders: &mut Folders, at: Timestamp) -> Listing {
        let mut listing = Listing {
            before: mem::take(folders),
            at,
            ..Listing::default()
        };
        for project in listing.entries(&places.projects).iter() {
            for entry in listing.entries(project).iter() {
                if entry.ends_in(".jsonl") {
                    listing.log(entry.clone(), Kind::Session);
                    continue;
                }
                let Some(session) = entry
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_owned)
                else {
                    continue;
                };
                for file in listing.entries(&entry.join("subagents")).iter() {
                    if file.ends_in(".meta.json") {
                        let transcript = AgentFiles::of_meta(file).transcript;
                        // By its name a transcript comes right before its meta.
                        let found = listing
                            .found
                            .last()
                            .filter(|found| found.path == transcript);
                        let changed = match found {
                            Some(found) => Ok(found.changed),
                            None => fs::metadata(&transcript)
                                .or_else(|_| fs::metadata(file))
                                .map(|meta| meta.changed()),
                        };
                        if let Ok(changed) = changed {
                            listing.metas.entry(session.clone()).or_default().push(
                                Meta {
                                    path: file.clone(),
                                    changed,
                                },
                            );
                        }
                    } else if file.ends_in(".jsonl") {
                        listing.log(file.clone(), Kind::Agent);
                    }
                }
            }
        }
        for folder in [places.stored.clone(), places.stored.join(UNNAMED)] {
            listing.stored(&folder);
        }
        for folder in listing.entries(&places.harness).iter() {
            let launcher = Launcher::at(folder.clone());
            listing.log(launcher.spends(), Kind::Spends);
            for session in listing.entries(&launcher.sessions()).iter() {
                for run in listing.entries(session).iter() {
                    if !run.starts_in("session_") {
                        continue;
                    }
                    for agent in listing.entries(&run.join("agents")).iter() {
                        listing.log(agent.join("wire.jsonl"), Kind::Wire);
                    }
                }
            }
        }
        for folder in places.jobs.folders() {
            for log in listing.entries(folder).iter() {
                if log.ends_in(".jsonl") {
                    listing.log(log.clone(), Kind::Jobs);
                }
            }
        }
        *folders = mem::take(&mut listing.listed);
        listing
    }

    /// Notes every transcript below `folder`, at any depth, but one that was listed in its chat before it moved here.
    fn stored(&mut self, folder: &Path) {
        for entry in self.entries(folder).iter() {
            if !entry.ends_in(".jsonl") {
                self.stored(entry);
                continue;
            }
            if let Some(found) = self.look(entry.clone(), Kind::Session)
                && self.files.insert(found.file)
            {
                self.found.push(found);
            }
        }
    }

    /// The entries of `folder` as [`Listing::read`] gives them, those of the listing before where it stands as it did.
    fn entries(&mut self, folder: &Path) -> Arc<[PathBuf]> {
        let stands = Stands::of(folder);
        if let Some((path, kept)) = self.before.0.remove_entry(folder)
            && stands == Some(kept.stands)
        {
            let entries = Arc::clone(&kept.entries);
            self.listed.0.insert(path, kept);
            return entries;
        }
        let missed = self.unread.len();
        let entries: Arc<[PathBuf]> = self.read(folder).into();
        if let Some(stands) = stands
            && missed == self.unread.len()
            && self.at.duration_since(stands.changed) > SETTLED
        {
            let entries = Arc::clone(&entries);
            self.listed
                .0
                .insert(folder.to_owned(), Folder { stands, entries });
        }
        entries
    }

    /// The entries of `folder` whose names do not start with a dot, sorted; none for a folder that is not there. A
    /// folder that fails to list is noted unread, with the entries listed before the failure.
    fn read(&mut self, folder: &Path) -> Vec<PathBuf> {
        let listed = match fs::read_dir(folder) {
            Ok(listed) => listed,
            Err(error) => {
                self.miss(folder, &error);
                return Vec::new();
            }
        };
        self.read += 1;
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

    /// Notes `path` as a log of `kind`, where [`Listing::look`] finds one.
    fn log(&mut self, path: PathBuf, kind: Kind) {
        if let Some(found) = self.look(path, kind) {
            self.files.insert(found.file);
            self.found.push(found);
        }
    }

    /// The log of `kind` at `path` when it is a regular file: a member's sandbox can leave a link, a FIFO or nothing under a
    /// log's name.
    fn look(&mut self, path: PathBuf, kind: Kind) -> Option<Found> {
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => Some(Found {
                path,
                kind,
                size: meta.len(),
                file: meta.ino(),
                changed: meta.changed(),
            }),
            Ok(_) => None,
            Err(error) => {
                self.miss(&path, &error);
                None
            }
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
    pub(crate) fn missed(&self, path: &Path) -> bool {
        self.unread.iter().any(|unread| path.starts_with(unread))
    }
}
