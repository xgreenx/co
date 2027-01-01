//! The store as its branch's last commit has it, for a decision that rests on what is committed.

use std::{
    cell::RefCell,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::Arc,
};

use co_core::ShortSha as _;
use co_github::GitObjects;

use super::{
    BRANCH,
    CURRENT,
    HEADS,
    ReadStore,
    StoreError,
    plans::Plans,
};
use crate::task::{
    TaskFile,
    Tasks,
};

/// git reads the commit's own objects: a replacement anyone can set in the clone would read as another file.
pub(crate) const OWN: &str = "--no-replace-objects";

/// The tasks a decision rests on: a git-backed store's branch at its last commit, resolved once and read by the branch's
/// full name from the main checkout, or from the store's own repository where the checkout says that it has one; so no file
/// in the store's folder decides which. A plain folder, which commits nothing, is as its files are.
pub struct Snapshot<'s> {
    store: &'s ReadStore,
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
    /// The plans at this commit, once one was asked for.
    plans: RefCell<Option<Arc<Plans>>>,
}

impl ReadStore {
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
        Ok(Snapshot {
            store: self,
            record,
        })
    }
}

impl Commit {
    /// The branch's last commit and the files it holds.
    fn of(store: &ReadStore) -> Result<Commit, StoreError> {
        let main = store.record_folder()?;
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
                let [mode, _, blob] =
                    <[&str; 3]>::try_from(meta.split(' ').collect::<Vec<_>>()).ok()?;
                mode.starts_with("100")
                    .then(|| (path.to_owned(), blob.to_owned()))
            })
            .collect();
        Ok(Commit {
            sha,
            blobs,
            read: RefCell::default(),
            plans: RefCell::default(),
        })
    }

    /// Reads `paths` from the commit in one git.
    fn fetch(
        &self,
        store: &ReadStore,
        place: &str,
        paths: &[&str],
    ) -> Result<(), StoreError> {
        let wanted: Vec<(&str, &str)> = paths
            .iter()
            .filter_map(|path| Some((*path, self.blobs.get(*path)?.as_str())))
            .collect();
        let input = wanted
            .iter()
            .map(|(_, blob)| format!("{blob}\n"))
            .collect::<String>();
        let main = store.record_folder()?;
        let out = store
            .git_in(&main)
            .bytes(&[OWN, "cat-file", "--batch"], input.into_bytes())?;
        let mut answers = GitObjects::of(&out);
        let mut read = self.read.borrow_mut();
        for (path, blob) in wanted {
            let no_blob = |said: String| StoreError::NoBlob {
                place: place.to_owned(),
                path: path.to_owned(),
                said,
            };
            let object = answers.read().map_err(|e| no_blob(e.to_string()))?;
            match object {
                Some(object) if object.kind == "blob" => {
                    read.insert(path.to_owned(), object.data)
                }
                Some(object) => {
                    return Err(no_blob(format!("{blob} is a {}", object.kind)))
                }
                None => return Err(no_blob(format!("{blob} missing"))),
            };
        }
        Ok(())
    }
}

impl Snapshot<'_> {
    /// The task's `plan.md` as `co plan` last wrote it: at the branch's last commit whose subject names
    /// `<task>: plan.md` or the task's creation, so a hand edit committed since, which any member can
    /// make, decides nothing that rests on the plan. Empty when `co plan` wrote none; a plain folder has only the file.
    pub fn planned(&self, task_id: &str) -> Result<String, StoreError> {
        let commit = match &self.record {
            Record::Folder => return self.text(task_id, TaskFile::Plan),
            Record::Empty => return Ok(String::new()),
            Record::Commit(commit) => commit,
        };
        let kept = commit.plans.borrow().clone();
        let plans = match kept {
            Some(plans) => plans,
            None => commit
                .plans
                .borrow_mut()
                .insert(self.store.plans(&commit.sha)?)
                .clone(),
        };
        Ok(plans.text(task_id))
    }
}

impl Tasks for Snapshot<'_> {
    fn place(&self) -> String {
        match &self.record {
            Record::Folder => self.store.place(),
            Record::Empty => format!("{BRANCH}, which has no commit"),
            Record::Commit(commit) => format!("{BRANCH} at {}", commit.sha.short_sha()),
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
            let log = |path: &str| {
                let name = path.split_once('/').map(|(_, name)| name);
                name.is_some_and(|name| {
                    name == CURRENT || TaskFile::log_part(name).is_some()
                })
            };
            let wanted: Vec<&str> = if log(path) {
                let read = commit.read.borrow();
                let logs = commit
                    .blobs
                    .keys()
                    .map(String::as_str)
                    .filter(|path| log(path));
                logs.filter(|log| !read.contains_key(*log)).collect()
            } else {
                vec![path]
            };
            commit.fetch(self.store, &self.place(), &wanted)?;
        }
        Ok(commit.read.borrow().get(path).cloned())
    }

    /// Files of the commit, those not read yet in one git.
    fn read_many(&self, paths: &[String]) -> Result<Vec<Option<Vec<u8>>>, StoreError> {
        if let Record::Commit(commit) = &self.record {
            let wanted: Vec<&str> = {
                let read = commit.read.borrow();
                paths
                    .iter()
                    .map(String::as_str)
                    .filter(|path| {
                        commit.blobs.contains_key(*path) && !read.contains_key(*path)
                    })
                    .collect()
            };
            if !wanted.is_empty() {
                commit.fetch(self.store, &self.place(), &wanted)?;
            }
        }
        paths.iter().map(|path| self.read(path)).collect()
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

    fn parts(&self, task_id: &str) -> Result<Vec<String>, StoreError> {
        let commit = match &self.record {
            Record::Folder => return self.store.parts(task_id),
            Record::Empty => return Ok(Vec::new()),
            Record::Commit(commit) => commit,
        };
        let names = commit.blobs.keys().filter_map(|path| path.split_once('/'));
        let names = names
            .filter(|(folder, _)| *folder == task_id)
            .map(|(_, name)| name);
        let mut parts: Vec<(u64, &str)> = names
            .filter_map(|name| Some((TaskFile::log_part(name)?, name)))
            .collect();
        parts.sort_unstable();
        Ok(parts.into_iter().map(|(_, name)| name.to_owned()).collect())
    }

    fn listed(&self, path: &str) -> Result<bool, StoreError> {
        match &self.record {
            Record::Folder => self.store.listed(path),
            Record::Empty => Ok(false),
            Record::Commit(commit) => Ok(commit.blobs.contains_key(path)),
        }
    }
}
