//! The store as its branch's last commit has it, for a decision that rests on what is committed.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use super::{BRANCH, CURRENT, HEADS, Store, StoreError};
use crate::task::{Task, TaskFile, Tasks};

/// git reads the commit's own objects: a replacement anyone can set in the clone would read as another file.
const OWN: &str = "--no-replace-objects";

/// The tasks a decision rests on: a git-backed store's branch at its last commit, resolved once and read from the
/// main checkout by the branch's full name, so no file in the store's own folder has a say; a plain folder, which
/// commits nothing, as its files are.
pub struct Snapshot<'s> {
    store: &'s Store,
    record: Record,
}

/// What a snapshot reads.
enum Record {
    /// The files of a plain folder.
    Folder,
    /// A checkout with no store: no task.
    Empty,
    /// The branch's last commit.
    Commit(Commit),
}

/// One commit of the branch and its files read so far.
struct Commit {
    sha: String,
    /// Each file's blob, by path; a link or a repository is no file.
    blobs: BTreeMap<String, String>,
    read: RefCell<BTreeMap<String, Vec<u8>>>,
}

impl Store {
    /// What is committed, for a decision that rests on it: the branch's last commit as it is now. Under the store
    /// lock, inside a write, that is the last write's commit.
    pub fn snapshot(&self) -> Result<Snapshot<'_>, StoreError> {
        let record = if !self.git {
            Record::Folder
        } else if self.check_out()? {
            Record::Commit(Commit::of(self)?)
        } else {
            Record::Empty
        };
        Ok(Snapshot { store: self, record })
    }
}

impl Commit {
    /// The branch's last commit and the files it holds.
    fn of(store: &Store) -> Result<Commit, StoreError> {
        let main = store.checkout();
        let git = store.git_in(&main);
        let sha = git
            .run(&[OWN, "show-ref", "--verify", "--hash", HEADS], None)
            .map_err(|source| StoreError::NoCommit {
                checkout: main.clone(),
                source,
            })?
            .trim()
            .to_owned();
        let listed = git.run(&[OWN, "ls-tree", "-r", "-z", &sha], None)?;
        let blobs = listed
            .split('\0')
            .filter_map(|entry| {
                let (meta, path) = entry.split_once('\t')?;
                let [mode, _, blob] = <[&str; 3]>::try_from(meta.split(' ').collect::<Vec<_>>()).ok()?;
                mode.starts_with("100").then(|| (path.to_owned(), blob.to_owned()))
            })
            .collect();
        Ok(Commit {
            sha,
            blobs,
            read: RefCell::default(),
        })
    }

    /// Reads `paths` from the commit in one git.
    fn fetch(&self, store: &Store, place: &str, paths: &[&str]) -> Result<(), StoreError> {
        let wanted: Vec<(&str, &str)> = paths
            .iter()
            .filter_map(|path| Some((*path, self.blobs.get(*path)?.as_str())))
            .collect();
        if wanted.is_empty() {
            return Ok(());
        }
        let input = wanted.iter().map(|(_, blob)| format!("{blob}\n")).collect::<String>();
        let main = store.checkout();
        let out = store
            .git_in(&main)
            .bytes(&[OWN, "cat-file", "--batch"], input.into_bytes())?;
        let mut rest = out.as_slice();
        let mut read = self.read.borrow_mut();
        for (path, _) in wanted {
            let no_blob = |said: &[u8]| StoreError::NoBlob {
                place: place.to_owned(),
                path: path.to_owned(),
                said: String::from_utf8_lossy(said).into_owned(),
            };
            let end = rest.iter().position(|byte| *byte == b'\n').unwrap_or(rest.len());
            let (header, after) = (&rest[..end], rest.get(end + 1..).unwrap_or_default());
            let size = match String::from_utf8_lossy(header)
                .split(' ')
                .collect::<Vec<_>>()
                .as_slice()
            {
                [_, "blob", size] => size.parse::<usize>().map_err(|_| no_blob(header))?,
                _ => return Err(no_blob(header)),
            };
            let data = after.get(..size).ok_or_else(|| no_blob(header))?;
            read.insert(path.to_owned(), data.to_vec());
            rest = after.get(size + 1..).unwrap_or_default();
        }
        Ok(())
    }
}

impl Snapshot<'_> {
    /// Reads `file` of each task of `task_ids` in one git, so [`Tasks::text`] of any of them starts none.
    pub fn read_ahead<'t>(
        &self,
        task_ids: impl IntoIterator<Item = &'t str>,
        file: TaskFile,
    ) -> Result<(), StoreError> {
        let Record::Commit(commit) = &self.record else {
            return Ok(());
        };
        let paths: Vec<String> = task_ids.into_iter().map(|id| format!("{id}/{file}")).collect();
        let unread: Vec<&str> = {
            let read = commit.read.borrow();
            let paths = paths.iter().map(String::as_str);
            paths.filter(|path| !read.contains_key(*path)).collect()
        };
        commit.fetch(self.store, &self.place(), &unread)
    }

    /// The task's `plan.md` as `co plan` last wrote it: at the branch's last commit whose subject names
    /// `<task>: plan.md`, so a hand edit committed since, which any member can make, decides nothing that rests on the
    /// plan. Empty when `co plan` wrote none; a plain folder has only the file.
    pub fn planned(&self, task_id: &str) -> Result<String, StoreError> {
        let commit = match &self.record {
            Record::Folder => return self.text(task_id, TaskFile::Plan),
            Record::Empty => return Ok(String::new()),
            Record::Commit(commit) => commit,
        };
        if !Task::is_id(task_id) {
            return Ok(String::new());
        }
        let path = format!("{task_id}/{}", TaskFile::Plan);
        let named = format!("--grep=(^|; ){task_id}: plan\\.md(;|$)");
        let main = self.store.checkout();
        let git = self.store.git_in(&main);
        let made = git.run(
            &[OWN, "log", "-1", "--format=%H", "-E", &named, &commit.sha, "--", &path],
            None,
        )?;
        let made = made.trim();
        if made.is_empty() {
            return Ok(String::new());
        }
        let shown = git.ask(&[OWN, "show", &format!("{made}:{path}")])?;
        Ok(if shown.succeeded() {
            String::from_utf8_lossy(&shown.stdout).into_owned()
        } else {
            String::new()
        })
    }
}

impl Tasks for Snapshot<'_> {
    fn place(&self) -> String {
        match &self.record {
            Record::Folder => self.store.place(),
            Record::Empty => format!("{BRANCH}, which has no commit"),
            Record::Commit(commit) => format!("{BRANCH} at {}", &commit.sha[..12.min(commit.sha.len())]),
        }
    }

    /// A file of the commit. The first log read reads every log of it in one git: a decision on a snapshot reads
    /// them all.
    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let commit = match &self.record {
            Record::Folder => return self.store.read(path),
            Record::Empty => return Ok(None),
            Record::Commit(commit) => commit,
        };
        if !commit.blobs.contains_key(path) {
            return Ok(None);
        }
        if !commit.read.borrow().contains_key(path) {
            let logs: Vec<String> = self
                .folders()?
                .iter()
                .map(|folder| format!("{folder}/{CURRENT}"))
                .collect();
            let wanted: Vec<&str> = if logs.iter().any(|log| log == path) {
                let read = commit.read.borrow();
                logs.iter()
                    .map(String::as_str)
                    .filter(|log| !read.contains_key(*log))
                    .collect()
            } else {
                vec![path]
            };
            commit.fetch(self.store, &self.place(), &wanted)?;
        }
        Ok(commit.read.borrow().get(path).cloned())
    }

    fn folders(&self) -> Result<BTreeSet<String>, StoreError> {
        match &self.record {
            Record::Folder => self.store.folders(),
            Record::Empty => Ok(BTreeSet::new()),
            Record::Commit(commit) => Ok(commit
                .blobs
                .keys()
                .filter_map(|path| path.split_once('/'))
                .filter(|(_, name)| *name == CURRENT)
                .map(|(folder, _)| folder.to_owned())
                .collect()),
        }
    }

    fn listed(&self, path: &str) -> bool {
        match &self.record {
            Record::Folder => self.store.listed(path),
            Record::Empty => false,
            Record::Commit(commit) => commit.blobs.contains_key(path),
        }
    }
}
