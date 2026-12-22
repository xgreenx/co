//! A fold over a log outside every task, kept between calls: each whole line once, the message log's older files
//! before its current one, across a rotation's rename.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::{CURRENT, MESSAGES, OnDisk, Store, StoreError};

/// How much of two files a comparison reads at a time.
const CHUNK: u64 = 1 << 20;
/// How often a read of a log starts while a rotation crosses each: one rotation takes [`ROTATE_AT`](super::ROTATE_AT)
/// bytes of new messages, so a log that crosses every read is broken, not busy.
const READS: usize = 3;

/// A fold's value and how far it read each file of its log: a later fold reads only the lines written since.
#[derive(Clone, Debug)]
pub struct Fold<T> {
    start: T,
    value: T,
    seen: Seen,
}

impl<T: Clone> Fold<T> {
    /// A fold that has read nothing, from `start`.
    pub fn new(start: T) -> Fold<T> {
        Fold {
            value: start.clone(),
            start,
            seen: Seen::default(),
        }
    }

    /// What it folded so far.
    pub fn value(&self) -> &T {
        &self.value
    }

    /// Back to its start, to read the log again from its first line.
    fn restart(&mut self) {
        self.value = self.start.clone();
        self.seen = Seen::default();
    }
}

/// How far a fold read each file, by the file's first line, and the files' state when it last read them.
#[derive(Clone, Debug, Default)]
struct Seen {
    reads: HashMap<Key, Reached>,
    stat: Option<Vec<Stat>>,
}

/// A file of a log, known by its first line, which a rotation's rename, a copy and a checkout all keep; a second file
/// of one pass that begins with the same line also by its name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    first: Vec<u8>,
    name: Option<OsString>,
}

/// Where a read of a file ended, and the last line it read, which must still end there.
#[derive(Clone, Debug, Default)]
struct Reached {
    end: u64,
    last: Vec<u8>,
}

/// One read of a log: its new whole lines, by file, and how far it read each file.
struct Pass {
    parts: Vec<Vec<u8>>,
    seen: Seen,
}

/// What a write, a rotation or a rewrite of a log's file changes.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stat {
    name: OsString,
    ino: u64,
    size: u64,
    modified_ns: i128,
}

impl Store {
    /// `fold` moved past the whole lines written to `folder`'s log since it last read it, each line once, by `step`.
    /// A log written anew, as after a write taken back and another appended in its place, is read again from its
    /// start. A failing step leaves `fold` to read the log again from its start.
    pub fn fold<'f, T: Clone, E: From<StoreError>>(
        &self,
        folder: &str,
        fold: &'f mut Fold<T>,
        mut step: impl FnMut(&mut T, &[u8]) -> Result<(), E>,
    ) -> Result<&'f T, E> {
        let mut fresh = fold.seen.reads.is_empty() && fold.seen.stat.is_none();
        let Pass { parts, seen } = loop {
            match self.since(folder, &fold.seen)? {
                Some(pass) => break pass,
                None if fresh => {
                    return Err(StoreError::Churning {
                        log: self.root.join(folder),
                    }
                    .into());
                }
                None => {
                    fold.restart();
                    fresh = true;
                }
            }
        };
        for part in &parts {
            if let Err(e) = step(&mut fold.value, part) {
                fold.restart();
                return Err(e);
            }
        }
        fold.seen = seen;
        Ok(&fold.value)
    }

    /// The whole lines of `folder`'s files past what `seen` covers, older files first, with `seen` moved past them;
    /// none when the log no longer holds what `seen` covers. A rename while reading starts the read again, so no line
    /// comes ahead of an older one, [`Store::uncrossed`] bounding how often.
    fn since(&self, folder: &str, seen: &Seen) -> Result<Option<Pass>, StoreError> {
        let directory = self.root.join(folder);
        self.uncrossed(folder, || {
            let Some(names) = self.older(folder)? else {
                return Ok(None);
            };
            let stat = Stat::each(&directory, &names);
            if seen.stat.as_ref() == Some(&stat) {
                return Ok(Some(Some(Pass {
                    parts: Vec::new(),
                    seen: seen.clone(),
                })));
            }
            let mut reads = Reads {
                seen: seen.reads.clone(),
                found: HashMap::new(),
            };
            let mut parts = Vec::new();
            for name in names.iter().map(OsString::as_os_str).chain([OsStr::new(CURRENT)]) {
                let path = directory.join(name);
                match reads.rest(&path).map_err(|source| StoreError::Io { path, source })? {
                    None => return Ok(Some(None)),
                    Some(part) if !part.is_empty() => parts.push(part),
                    Some(_) => {}
                }
            }
            if self.older(folder)?.as_ref() != Some(&names) {
                return Ok(None);
            }
            if !seen.reads.keys().all(|key| reads.found.contains_key(key)) {
                return Ok(Some(None));
            }
            Ok(Some(Some(Pass {
                parts,
                seen: Seen {
                    reads: reads.seen,
                    stat: Some(stat),
                },
            })))
        })
    }

    /// What `read` makes of `folder`'s log, none where a rotation's rename crossed that read: read again then,
    /// [`READS`] times in all, and refused as [`StoreError::Churning`] when each was crossed.
    pub(crate) fn uncrossed<T>(
        &self,
        folder: &str,
        read: impl Fn() -> Result<Option<T>, StoreError>,
    ) -> Result<T, StoreError> {
        for _ in 0..READS {
            if let Some(whole) = read()? {
                return Ok(whole);
            }
        }
        Err(StoreError::Churning {
            log: self.root.join(folder),
        })
    }

    /// The message log's older files, oldest first, by the number in their name; a task's log is its current file
    /// alone. A link or a folder is none of them. None where a listed file is gone: a rename crossed the listing.
    pub(super) fn older(&self, folder: &str) -> Result<Option<Vec<OsString>>, StoreError> {
        let directory = self.root.join(folder);
        let mut names = Vec::new();
        for name in self.logs(folder)? {
            let path = directory.join(&name);
            match fs::symlink_metadata(&path) {
                Ok(info) if info.is_file() => names.push(name),
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(source) => return Err(StoreError::Io { path, source }),
            }
        }
        names.sort_by(|a, b| {
            Number::of(a)
                .cmp(&Number::of(b))
                .then_with(|| a.as_bytes().cmp(b.as_bytes()))
        });
        Ok(Some(names))
    }

    /// Every name in the message log's folder that ends in `.jsonl`, but its current file's, of any kind: a link or a
    /// folder still holds its number, so a rotation numbers past it. A task's folder has none.
    pub(super) fn logs(&self, folder: &str) -> Result<Vec<OsString>, StoreError> {
        if folder != MESSAGES {
            return Ok(Vec::new());
        }
        let directory = self.root.join(folder);
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(StoreError::Io {
                    path: directory,
                    source,
                });
            }
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|source| StoreError::Io {
                path: directory.clone(),
                source,
            })?;
            let name = entry.file_name();
            if name.as_bytes().ends_with(b".jsonl") && name != CURRENT {
                names.push(name);
            }
        }
        Ok(names)
    }
}

/// The first number in a file's name, compared by value at any length; 0 for a name with none.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Number<'a> {
    length: usize,
    digits: &'a [u8],
}

impl<'a> Number<'a> {
    /// The first run of digits in `name`, without its leading zeros.
    pub(super) fn of(name: &'a OsStr) -> Number<'a> {
        let bytes = name.as_bytes();
        let Some(start) = bytes.iter().position(u8::is_ascii_digit) else {
            return Number { length: 0, digits: &[] };
        };
        let run = &bytes[start..];
        let digits = &run[..run.iter().position(|b| !b.is_ascii_digit()).unwrap_or(run.len())];
        let digits = &digits[digits.iter().position(|b| *b != b'0').unwrap_or(digits.len())..];
        Number {
            length: digits.len(),
            digits,
        }
    }

    /// Its value; none past `u64`.
    pub(super) fn value(&self) -> Option<u64> {
        self.digits
            .iter()
            .try_fold(0u64, |n, digit| n.checked_mul(10)?.checked_add(u64::from(digit - b'0')))
    }
}

impl Stat {
    /// Each file's name, inode, size and change time; a file gone is left out.
    fn each(directory: &Path, names: &[OsString]) -> Vec<Stat> {
        names
            .iter()
            .map(OsString::as_os_str)
            .chain([OsStr::new(CURRENT)])
            .filter_map(|name| {
                let info = fs::symlink_metadata(directory.join(name)).ok()?;
                Some(Stat {
                    name: name.to_owned(),
                    ino: info.ino(),
                    size: info.size(),
                    modified_ns: i128::from(info.mtime()) * 1_000_000_000 + i128::from(info.mtime_nsec()),
                })
            })
            .collect()
    }
}

/// One pass's reads of a log's files: how far each file is read, by its key, and the file each key was found in.
struct Reads {
    seen: HashMap<Key, Reached>,
    found: HashMap<Key, PathBuf>,
}

impl Reads {
    /// A regular file's whole lines past what was seen of its first line, which joins what was found. A second file
    /// of one pass that begins with the same line is covered by the first as far as that one reached, as when an
    /// older file holds the current one; past it, or where the two differ, it is read under a key of its own name.
    /// None when a file known from an earlier pass no longer holds the line its read ended on, as after a write undone
    /// and another appended in its place, or is shorter.
    fn rest(&mut self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        let Some(mut file) = LogFile::open(path)? else {
            return Ok(Some(Vec::new()));
        };
        let info = file.0.get_ref().metadata()?;
        let size = info.len();
        let mut first = Vec::new();
        if !info.is_file() || {
            file.0.read_until(b'\n', &mut first)?;
            !first.ends_with(b"\n")
        } {
            return Ok(Some(Vec::new()));
        }
        let mut key = Key { first, name: None };
        if let Some(earlier) = self.found.get(&key).cloned() {
            let reached = self.seen.get(&key).cloned().unwrap_or_default();
            let agree = file.same(&earlier, size.min(reached.end))?;
            if agree && size <= reached.end {
                return Ok(Some(Vec::new()));
            }
            key.name = path.file_name().map(OsStr::to_owned);
            self.seen
                .entry(key.clone())
                .or_insert(if agree { reached } else { Reached::default() });
        }
        let Reached { end: start, last } = self.seen.get(&key).cloned().unwrap_or_default();
        if size < start || !last.is_empty() && !file.ends_at(start, &last)? {
            return Ok(None);
        }
        self.found.insert(key.clone(), path.to_path_buf());
        if size == start {
            return Ok(Some(Vec::new()));
        }
        file.0.seek(SeekFrom::Start(start))?;
        let mut data = file.up_to(size - start)?;
        data.truncate(data.iter().rposition(|b| *b == b'\n').map_or(0, |at| at + 1));
        if let Some((_, before)) = data.split_last() {
            let from = before.iter().rposition(|b| *b == b'\n').map_or(0, |at| at + 1);
            self.seen.insert(
                key,
                Reached {
                    end: start + data.len() as u64,
                    last: data[from..].to_vec(),
                },
            );
        }
        Ok(Some(data))
    }
}

/// A file of a log, open to read.
struct LogFile(BufReader<File>);

impl LogFile {
    /// The file at `path`; none when it is missing, a link or no regular file. Any other failure to open it is an
    /// error, so a fold never takes an unreadable file for an absent one.
    fn open(path: &Path) -> io::Result<Option<LogFile>> {
        Ok(OnDisk(path).open()?.map(|file| LogFile(BufReader::new(file))))
    }

    /// Whether it and the file at `path` hold the same first `size` bytes.
    fn same(&mut self, path: &Path, mut size: u64) -> io::Result<bool> {
        let Some(mut other) = LogFile::open(path)? else {
            return Ok(false);
        };
        self.0.seek(SeekFrom::Start(0))?;
        while size > 0 {
            let chunk = size.min(CHUNK);
            if self.up_to(chunk)? != other.up_to(chunk)? {
                return Ok(false);
            }
            size -= chunk;
        }
        Ok(true)
    }

    /// Whether `line` is what it holds just before `end`.
    fn ends_at(&mut self, end: u64, line: &[u8]) -> io::Result<bool> {
        let Some(start) = end.checked_sub(line.len() as u64) else {
            return Ok(false);
        };
        self.0.seek(SeekFrom::Start(start))?;
        Ok(self.up_to(line.len() as u64)? == line)
    }

    /// Up to `limit` bytes from where it is, fewer only at its end.
    fn up_to(&mut self, limit: u64) -> io::Result<Vec<u8>> {
        let mut data = Vec::new();
        (&mut self.0).take(limit).read_to_end(&mut data)?;
        Ok(data)
    }
}
