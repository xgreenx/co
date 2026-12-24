//! What cargo wrote into a build folder, told by cargo's own names; anything else in it stays.

use std::ffi::OsStr;
use std::fs::{self, DirEntry, File};
use std::io;
use std::path::{Path, PathBuf};

use rustix::fs::{FlockOperation, flock};
use rustix::io::Errno;

/// The files by which cargo marks a folder as its own.
const MARKS: [&str; 2] = ["CACHEDIR.TAG", ".rustc_info.json"];
/// The folders cargo fills for a profile.
const PARTS: [&str; 5] = [".fingerprint", "build", "deps", "examples", "incremental"];
/// The files cargo locks while it builds a profile.
const LOCKS: [&str; 3] = [".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock"];

/// A folder cargo builds into.
pub(crate) struct BuildFolder<'a>(pub(crate) &'a Path);

/// What stands in a build folder.
#[derive(Default)]
pub(crate) struct Found {
    /// What cargo wrote and writes again.
    pub(crate) cargos: Vec<PathBuf>,
    /// What else is there.
    pub(crate) others: Vec<PathBuf>,
    /// The folders cargo locks while it builds in them.
    profiles: Vec<PathBuf>,
}

impl BuildFolder<'_> {
    /// Whether cargo marked it as its own.
    pub(crate) fn is_cargos(&self) -> bool {
        MARKS.iter().all(|mark| self.0.join(mark).is_file())
    }

    /// What stands in it. A profile's folder is one that holds cargo's lock; it stands at the top, or in the folder of
    /// a target.
    pub(crate) fn found(&self) -> io::Result<Found> {
        let mut found = Found::default();
        for entry in BuildFolder::entries(self.0)? {
            let path = entry.path();
            if MARKS.iter().any(|mark| entry.file_name() == *mark) {
                continue;
            }
            if !entry.file_type()?.is_dir() {
                found.others.push(path);
            } else if BuildFolder::is_profile(&path) {
                found.profile(&path)?;
            } else {
                found.target(&path)?;
            }
        }
        Ok(found)
    }

    fn is_profile(folder: &Path) -> bool {
        LOCKS.iter().any(|lock| folder.join(lock).is_file())
    }

    fn entries(folder: &Path) -> io::Result<Vec<DirEntry>> {
        let mut entries = fs::read_dir(folder)?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_by_key(DirEntry::file_name);
        Ok(entries)
    }
}

impl Found {
    /// The folder `target` of another machine's kind: its profiles, or one thing that is not cargo's.
    fn target(&mut self, target: &Path) -> io::Result<()> {
        let entries = BuildFolder::entries(target)?;
        if !entries.iter().any(|entry| BuildFolder::is_profile(&entry.path())) {
            self.others.push(target.to_owned());
            return Ok(());
        }
        for entry in entries {
            let path = entry.path();
            match entry.file_type()?.is_dir() && BuildFolder::is_profile(&path) {
                true => self.profile(&path)?,
                false if MARKS.iter().any(|mark| entry.file_name() == *mark) => {}
                false => self.others.push(path),
            }
        }
        Ok(())
    }

    fn profile(&mut self, profile: &Path) -> io::Result<()> {
        self.profiles.push(profile.to_owned());
        for entry in BuildFolder::entries(profile)? {
            let (path, name) = (entry.path(), entry.file_name());
            let kind = entry.file_type()?;
            if LOCKS.iter().any(|lock| name == *lock) {
                continue;
            }
            let cargos = match kind.is_dir() {
                true => PARTS.iter().any(|part| name == *part),
                false => kind.is_file() && Found::is_output(&path),
            };
            match cargos {
                true => self.cargos.push(path),
                false => self.others.push(path),
            }
        }
        Ok(())
    }

    /// Whether the file `path` is a build's result, beside which cargo writes a `.d` file, or that `.d` file.
    fn is_output(path: &Path) -> bool {
        match path.extension().and_then(OsStr::to_str) {
            Some("d") => true,
            None | Some("rlib" | "rmeta" | "a" | "so" | "dylib" | "wasm") => path.with_extension("d").is_file(),
            Some(_) => false,
        }
    }

    /// Every lock of its profiles; none while a build holds one.
    pub(crate) fn hold(&self) -> io::Result<Option<Held>> {
        let locks = self
            .profiles
            .iter()
            .flat_map(|profile| LOCKS.map(|lock| profile.join(lock)));
        Held::of(locks)
    }
}

/// Locks that keep a program from working until they are dropped.
#[derive(Default)]
pub(crate) struct Held(Vec<File>);

impl Held {
    /// The locks at `paths`, of which a missing one keeps nobody; none while a process holds one.
    pub(crate) fn of(paths: impl Iterator<Item = PathBuf>) -> io::Result<Option<Held>> {
        let mut held = Held(Vec::new());
        for path in paths {
            let file = match File::open(path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                file => file?,
            };
            match flock(&file, FlockOperation::NonBlockingLockExclusive) {
                Ok(()) => held.0.push(file),
                Err(Errno::WOULDBLOCK) => return Ok(None),
                Err(error) => return Err(error.into()),
            }
        }
        Ok(Some(held))
    }
}
