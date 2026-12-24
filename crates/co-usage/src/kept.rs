//! The tally's reads as it keeps them on disk, so a restart reads each log on from where the last daemon stopped.
//! Each log has two files under the folder, named by a digest of its path: its cursor, replaced whole after each
//! read that moved it, and its entries, appended to. The cursor names how many bytes of the entries file hold
//! entries, so an append cut short by the daemon's end is dropped at the next start. The folder's `code` file names the
//! build whose readers wrote it: one that reads logs otherwise starts over, and answers from `answered.json`, the last
//! answer that had read every log, until it has read them all again.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, BufWriter, ErrorKind, Read as _, Seek as _, SeekFrom, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use co_core::Replace as _;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::document::{Document, VERSION};
use crate::log::{Cursor, Entry, Log};
use crate::refs::Words;

/// The name of what a log is read to: kept reads are read back only by a build that has the same. A change of a
/// [`Cursor`], of an [`Entry`] or of what they count of a line takes a new name, and every log is read again.
pub const READS: &str = "e6c5e2f83beb1c11be5245707f17415f42f7776dc7cc8a3b1e0c9b1cdaa4d883";
const CURSOR: &str = "cursor";
const ENTRIES: &str = "entries";
const SEEN: &str = "seen.json";
const ANSWERED: &str = "answered.json";

/// The last answer that had read every log, and when it was answered: borrowed as it is written, owned as it is read.
#[derive(Serialize, Deserialize)]
struct AnsweredFile<D> {
    at: Timestamp,
    document: D,
}

/// A log's cursor file.
#[derive(Serialize, Deserialize)]
struct CursorFile {
    /// The log it reads.
    path: PathBuf,
    /// How far.
    cursor: Cursor,
    /// The bytes of the entries file that hold its entries.
    entries: u64,
}

/// The folder the tally keeps its reads in.
#[derive(Clone, Debug)]
pub struct Kept {
    folder: PathBuf,
}

/// What a start finds kept.
pub enum Loaded {
    /// This build's reads, by log.
    Reads(BTreeMap<PathBuf, KeptLog>),
    /// None: another build kept them, and they went, or they did not load. Every log is read from its start.
    Dropped,
}

/// A log as kept: its cursor and entries, and the length of its entries file.
pub struct KeptLog {
    /// The log.
    pub log: Log,
    /// The bytes of its entries file that hold entries.
    pub entries: u64,
}

impl Kept {
    /// The reads kept in `folder`.
    pub fn at(folder: PathBuf) -> Kept {
        Kept { folder }
    }

    fn logs(&self) -> PathBuf {
        self.folder.join("logs")
    }

    /// Where a log's files are: a digest of its path.
    fn name(&self, path: &Path) -> PathBuf {
        let digest = Sha256::digest(path.as_os_str().as_encoded_bytes());
        self.logs().join(&hex::encode(digest)[..32])
    }

    /// Every log kept by a build that reads logs as this one does; dropped when another build kept them, whose files
    /// go. The refs their turns name are held in `words`.
    pub fn load(&self, words: &mut Words) -> Loaded {
        let mut found = BTreeMap::new();
        match self.code() {
            Ok(true) => {}
            Ok(false) => return Loaded::Dropped,
            Err(error) => {
                tracing::warn!(path = %self.folder.display(), %error, "co usage: every log is read from its start");
                return Loaded::Dropped;
            }
        }
        let entries = match fs::read_dir(self.logs()) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Loaded::Reads(found),
            Err(error) => {
                tracing::warn!(path = %self.logs().display(), %error, "co usage: every log is read from its start");
                return Loaded::Dropped;
            }
        };
        for entry in entries.flatten() {
            let file = entry.path();
            if file.extension().is_none_or(|extension| extension != CURSOR) {
                continue;
            }
            match Kept::kept(&file, words) {
                Ok((path, kept)) => {
                    found.insert(path, kept);
                }
                Err(error) => {
                    tracing::warn!(path = %file.display(), %error, "co usage: its log is read from its start");
                }
            }
        }
        Loaded::Reads(found)
    }

    /// Checks the folder's `code`, whether this build kept its reads: another build's reads go and this build's code is
    /// written.
    fn code(&self) -> io::Result<bool> {
        DirBuilder::new().recursive(true).mode(0o700).create(self.logs())?;
        let file = self.folder.join("code");
        match fs::read_to_string(&file) {
            Ok(code) if code == READS => return Ok(true),
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        for entry in fs::read_dir(self.logs())?.flatten() {
            fs::remove_file(entry.path())?;
        }
        file.replace_with(READS.as_bytes())?;
        Ok(false)
    }

    /// A cursor file's log, with the entries its entries file holds.
    fn kept(file: &Path, words: &mut Words) -> io::Result<(PathBuf, KeptLog)> {
        let cursor: CursorFile = serde_json::from_slice(&fs::read(file)?)?;
        let mut log = Log::new(cursor.cursor.kind());
        log.cursor = cursor.cursor;
        let mut text = Vec::new();
        if cursor.entries > 0 {
            File::open(file.with_extension(ENTRIES))?
                .take(cursor.entries)
                .read_to_end(&mut text)?;
        }
        if text.len() as u64 != cursor.entries {
            return Err(io::Error::new(ErrorKind::UnexpectedEof, "its entries file is short"));
        }
        let entries = text
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(serde_json::from_slice::<Entry>)
            .collect::<Result<Vec<_>, _>>()?;
        log.add(&entries, words);
        log.trim();
        Ok((
            cursor.path,
            KeptLog {
                log,
                entries: cursor.entries,
            },
        ))
    }

    /// Appends `added` to the log's entries file, then replaces its cursor; returns the entries file's new length.
    pub fn save(&self, path: &Path, log: &Log, kept: u64, added: &[Entry]) -> io::Result<u64> {
        let name = self.name(path);
        let mut length = kept;
        if !added.is_empty() {
            let mut file = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .mode(0o600)
                .open(name.with_extension(ENTRIES))?;
            // Bytes past the kept length are an append the daemon's end cut short.
            file.set_len(kept)?;
            file.seek(SeekFrom::Start(kept))?;
            let mut writer = BufWriter::new(&mut file);
            for entry in added {
                serde_json::to_writer(&mut writer, entry)?;
                writer.write_all(b"\n")?;
            }
            writer.flush()?;
            drop(writer);
            length = file.stream_position()?;
        }
        let cursor = CursorFile {
            path: path.to_owned(),
            cursor: log.cursor.clone(),
            entries: length,
        };
        name.with_extension(CURSOR)
            .replace_with(&serde_json::to_vec(&cursor)?)?;
        Ok(length)
    }

    /// Removes the files of a log that is gone.
    pub fn forget(&self, path: &Path) {
        let name = self.name(path);
        for file in [name.with_extension(CURSOR), name.with_extension(ENTRIES)] {
            if let Err(error) = fs::remove_file(&file)
                && error.kind() != ErrorKind::NotFound
            {
                tracing::warn!(path = %file.display(), %error, "co usage: a gone log's file stays");
            }
        }
    }

    /// Each app id's Claude ids as process records showed them, kept for good; none when nothing was kept.
    pub fn seen(&self) -> BTreeMap<String, BTreeSet<String>> {
        let file = self.folder.join(SEEN);
        match fs::read(&file) {
            Ok(text) => serde_json::from_slice(&text).unwrap_or_else(|error| {
                tracing::warn!(path = %file.display(), %error, "co usage: no session seen before");
                BTreeMap::new()
            }),
            Err(error) => {
                if error.kind() != ErrorKind::NotFound {
                    tracing::warn!(path = %file.display(), %error, "co usage: no session seen before");
                }
                BTreeMap::new()
            }
        }
    }

    /// Keeps each app id's Claude ids.
    pub fn keep_seen(&self, seen: &BTreeMap<String, BTreeSet<String>>) -> io::Result<()> {
        DirBuilder::new().recursive(true).mode(0o700).create(&self.folder)?;
        self.folder.join(SEEN).replace_with(&serde_json::to_vec(seen)?)
    }

    /// The last answer that had read every log, as kept, with `kept` saying when it was answered: any build reads it,
    /// where another build's reads do not load. None when none was kept, or it is of another version.
    pub fn answered(&self) -> Option<Document> {
        let file = self.folder.join(ANSWERED);
        let text = match fs::read(&file) {
            Ok(text) => text,
            Err(error) => {
                if error.kind() != ErrorKind::NotFound {
                    tracing::warn!(path = %file.display(), %error, "co usage: no full answer kept");
                }
                return None;
            }
        };
        match serde_json::from_slice::<AnsweredFile<Document>>(&text) {
            Ok(AnsweredFile { at, mut document }) if document.v == VERSION => {
                document.kept = Some(at);
                Some(document)
            }
            Ok(_) => None,
            Err(error) => {
                tracing::warn!(path = %file.display(), %error, "co usage: no full answer kept");
                None
            }
        }
    }

    /// Keeps `document`, an answer at `at` that had read every log.
    pub fn keep_answered(&self, document: &Document, at: Timestamp) -> io::Result<()> {
        DirBuilder::new().recursive(true).mode(0o700).create(&self.folder)?;
        self.folder
            .join(ANSWERED)
            .replace_with(&serde_json::to_vec(&AnsweredFile { at, document })?)
    }
}
