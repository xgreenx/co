//! The store brought to its last commit before a write: people's edits are committed, and a change to a file only co
//! writes is dropped.

use std::fs;

use co_core::{
    Fold as _,
    IfThere as _,
    RunError,
};

use super::{
    HEADS,
    ReadStore,
    Store,
    StoreError,
    mark::REFS,
    turn::{
        LOCK,
        Turn,
    },
};
use crate::task::TaskFile;

/// What `git status` says of a file the index holds as the last commit has it, or not at all: edited, untracked,
/// ignored. " D" may be one announced to the index and deleted since.
const UNSTAGED: [&str; 3] = [" M", "??", "!!"];
/// A merge or a cherry-pick somebody left unfinished: git's next commit would take its parents or its author.
const UNFINISHED: [&str; 2] = ["MERGE_HEAD", "CHERRY_PICK_HEAD"];

/// What asks git for each file of the index with its flags.
const FLAGS: [&str; 3] = ["ls-files", "-v", "-z"];
/// What asks git for each path that is not as in the last commit.
const STATUS: [&str; 6] = [
    "status",
    "--porcelain",
    "-z",
    "--untracked-files=all",
    "--ignored=matching",
    "--no-renames",
];

/// Asks without writing the index: a writer may hold it.
const READ_ONLY: &str = "--no-optional-locks";

/// The store found as its last commit left it, before the write took the store lock.
pub(crate) struct Look {
    /// The lock's number, read before all else.
    pub(crate) turn: Turn,
    /// The branch's last commit.
    pub(crate) tip: String,
}

impl Store {
    /// The store where it is as its last commit left it, asked before the write takes the store lock, so that no other
    /// write waits for the answer. It changes nothing: what is to settle is settled under the lock.
    pub(crate) fn look(&self) -> Result<Option<Look>, StoreError> {
        // A write that landed may still bring the index to the branch.
        drop(self.index_lock()?);
        let Some(turn) =
            Turn::whole(&self.root.join(LOCK)).map_err(|e| self.io(LOCK, e))?
        else {
            return Ok(None);
        };
        let status: Vec<&str> = [READ_ONLY].into_iter().chain(STATUS).collect();
        let [refs, flags, status] = self.ask_at_once([&REFS, &FLAGS, &status]);
        let git = self.git_folder()?;
        let on_branch = fs::read_to_string(git.join("HEAD"))
            .is_ok_and(|head| head == format!("ref: {HEADS}\n"));
        let clean = on_branch
            && self.untouched(&status?)?
            && !flags?.split('\0').any(ReadStore::flagged)
            && !UNFINISHED
                .iter()
                .any(|name| git.join(name).try_exists().unwrap_or(true));
        let tip = Store::marked(&refs?).filter(|_| clean);
        Ok(tip.map(|tip| Look { turn, tip }))
    }

    /// Measures the branch against the mark, then brings the store to its last commit: an uncommitted change to a file
    /// only co writes is dropped, and the edits people made to the others are committed, their folders named in the
    /// journal. Git is asked all it takes at once, and nothing is written before each answer is there.
    pub(crate) fn settle(&self) -> Result<(), StoreError> {
        let index = self.index_lock()?;
        let [refs, flags, status] = self.ask_at_once([&REFS, &FLAGS, &STATUS]);
        self.follow(&refs?)?;
        let head = self.git_folder()?.join("HEAD");
        if fs::read_to_string(&head).ok().as_deref() != Some(&format!("ref: {HEADS}\n")) {
            // An older git's HEAD may be a link to the branch's file.
            let on = self.run(&["rev-parse", "--symbolic-full-name", "HEAD"], None)?;
            let on = on.trim();
            if on != HEADS {
                return Err(StoreError::OffBranch {
                    root: self.root.clone(),
                    on: if on == "HEAD" {
                        "no branch".to_owned()
                    } else {
                        on.to_owned()
                    },
                });
            }
        }
        // A flag may hide a change from the status that was asked beside it.
        let entries = match self.clear(&flags?)? {
            true => self.status()?,
            false => ReadStore::entries(&status?),
        };
        let edits = self.drop_unwritten(entries)?;
        if edits.is_empty() {
            drop(index);
            return Ok(());
        }
        match self.run(&["add", "-A", "--ignore-errors"], Some(&edits)) {
            // An editor's own temporary file was gone again, or git cannot read one of them.
            Err(RunError::Failed { stderr, .. }) => {
                tracing::warn!(%stderr, "co-store: an edit waits for the next write");
            }
            Err(e) => return Err(e.into()),
            Ok(_) => {}
        }
        let staged = self.staged()?;
        let owned: Vec<String> = staged
            .keys()
            .filter(|path| Store::owned(path))
            .cloned()
            .collect();
        if !owned.is_empty() {
            self.run(&["reset", "-q"], Some(&owned))?;
        }
        if staged.len() > owned.len() {
            self.commit_staged("Edits to task files")?;
            let edited = staged.keys().filter(|path| !Store::owned(path));
            let folders = edited
                .filter_map(|path| Store::folder_of(path))
                .map(str::to_owned);
            self.journal_folders(&folders.collect());
        }
        drop(index);
        Ok(())
    }

    /// Restores the files only co writes (events, status, threads) to their last commit, by the `entries` of the
    /// status; returns the other paths that changed. co commits each write whole, so an uncommitted change to them is a
    /// write a crash cut short, or an edit that did not come through co; neither is published. An edit hidden from git by
    /// an ignore rule, an index flag, a link or another spelling of the name is one too.
    fn drop_unwritten(
        &self,
        mut entries: Vec<(String, String)>,
    ) -> Result<Vec<String>, StoreError> {
        let git = self.git_folder()?;
        if entries
            .iter()
            .any(|(state, _)| !UNSTAGED.contains(&state.as_str()))
            || UNFINISHED
                .iter()
                .any(|name| git.join(name).try_exists().unwrap_or(true))
        {
            self.run(&["reset", "-q"], None)?;
            // A sparse checkout's reset flags what it leaves out.
            self.unflag()?;
            entries = self.status()?;
        }
        let (mut new, mut changed, mut edits) = (Vec::new(), Vec::new(), Vec::new());
        for (state, path) in &entries {
            if let Some(folder) = path.strip_suffix('/') {
                // An ignored folder, or a repository.
                if Store::holds_owned(folder) {
                    if state != "!!" {
                        return Err(StoreError::Repository {
                            path: self.root.join(folder),
                        });
                    }
                    self.inside(folder, &mut new)?;
                }
            } else if self.stands_in(path) {
                if state == "??" || state == "!!" {
                    &mut new
                } else {
                    &mut changed
                }
                .push(path.clone());
            } else if state != "!!" {
                edits.push(path.clone());
            }
        }
        // A folder replaced by a link is restored whole.
        let replaced: Vec<String> = new
            .iter()
            .filter(|link| {
                entries
                    .iter()
                    .any(|(_, path)| path.starts_with(&format!("{link}/")))
            })
            .cloned()
            .collect();
        for path in &changed {
            self.report_dropped(path)?;
        }
        // A part of a task's log goes last: until `events.jsonl` is back, it alone holds the older lines.
        let (parts, new): (Vec<_>, Vec<_>) = new.into_iter().partition(|path| {
            let name = path.rsplit('/').next().unwrap_or_default();
            TaskFile::log_part(name).is_some()
        });
        self.drop_new(&new)?;
        if !changed.is_empty() || !replaced.is_empty() {
            let paths: Vec<String> = changed.iter().chain(&replaced).cloned().collect();
            self.run(&["checkout", "-q", "HEAD"], Some(&paths))?;
        }
        self.drop_new(&parts)?;
        Ok(edits
            .into_iter()
            .filter(|path| {
                !replaced
                    .iter()
                    .any(|link| path.starts_with(&format!("{link}/")))
            })
            .collect())
    }

    /// Removes `paths`, files only co writes that no write committed.
    fn drop_new(&self, paths: &[String]) -> Result<(), StoreError> {
        for path in paths {
            tracing::warn!(%path, "co-store: dropped a file no co write committed");
            fs::remove_file(self.writable(path)?)
                .if_there()
                .map_err(|e| self.io(path, e))?;
        }
        Ok(())
    }
}

impl ReadStore {
    /// Whether what [`STATUS`] answered names nothing to settle: only ignored files that co did not write.
    fn untouched(&self, status: &str) -> Result<bool, StoreError> {
        for (state, path) in ReadStore::entries(status) {
            let mut stand = Vec::new();
            match path.strip_suffix('/') {
                Some(folder) if Store::holds_owned(folder) => {
                    self.inside(folder, &mut stand)?
                }
                None if self.stands_in(&path) => return Ok(false),
                _ => {}
            }
            if state != "!!" || !stand.is_empty() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether an entry that [`FLAGS`] answered with has a flag that keeps git from seeing a change to its file.
    fn flagged(entry: &str) -> bool {
        entry.starts_with('S') || entry.starts_with(|c: char| c.is_lowercase())
    }

    /// Each path that is not as in the last commit, after git's two letters: the index's state and the file's.
    fn status(&self) -> Result<Vec<(String, String)>, StoreError> {
        Ok(ReadStore::entries(&self.run(&STATUS, None)?))
    }

    /// The same, of what [`STATUS`] answered.
    fn entries(answer: &str) -> Vec<(String, String)> {
        let entries: Vec<&str> = answer.split('\0').collect();
        entries[..entries.len().saturating_sub(1)]
            .iter()
            .filter_map(|entry| {
                Some((entry.get(..2)?.to_owned(), entry.get(3..)?.to_owned()))
            })
            .collect()
    }
}

impl Store {
    /// Whether `path` is a task folder, its `threads`, or a file only co writes.
    fn holds_owned(path: &str) -> bool {
        let folded = path.fold();
        let parts: Vec<&str> = folded.split('/').collect();
        parts.len() == 1 || parts[1..] == ["threads"] || Store::owned(path)
    }
}

impl ReadStore {
    /// Whether a reader takes `path` for what co wrote: it has an owned file's name, or is a link to a folder of them.
    fn stands_in(&self, path: &str) -> bool {
        Store::owned(path)
            || self.root.join(path).is_symlink() && Store::holds_owned(path)
    }

    /// The files that stand in for co's own in an ignored folder, which git lists as one entry.
    fn inside(&self, ignored: &str, found: &mut Vec<String>) -> Result<(), StoreError> {
        let entries =
            fs::read_dir(self.root.join(ignored)).map_err(|e| self.io(ignored, e))?;
        for entry in entries {
            let entry = entry.map_err(|e| self.io(ignored, e))?;
            let path = format!("{ignored}/{}", entry.file_name().to_string_lossy());
            let kind = entry.file_type().map_err(|e| self.io(&path, e))?;
            if kind.is_dir() {
                if Store::holds_owned(&path) {
                    self.inside(&path, found)?;
                }
            } else if self.stands_in(&path) {
                found.push(path);
            }
        }
        Ok(())
    }
}

impl Store {
    /// Clears the index flags that keep git from seeing a change to a file.
    pub(crate) fn unflag(&self) -> Result<(), StoreError> {
        self.clear(&self.run(&FLAGS, None)?).map(drop)
    }

    /// Clears those that [`FLAGS`] answered with; whether there was one.
    fn clear(&self, listed: &str) -> Result<bool, StoreError> {
        let flagged: Vec<&str> = listed
            .split('\0')
            .filter(|entry| ReadStore::flagged(entry))
            .filter_map(|entry| entry.get(2..))
            .collect();
        if flagged.is_empty() {
            return Ok(false);
        }
        for flag in ["--no-skip-worktree", "--no-assume-unchanged"] {
            let mut args = vec!["update-index", flag, "--"];
            args.extend(&flagged);
            self.run(&args, None)?;
        }
        Ok(true)
    }

    /// Names the first line of an uncommitted change co is about to drop: a cut write or a forged edit.
    fn report_dropped(&self, path: &str) -> Result<(), StoreError> {
        let mut line = 0;
        for text in self
            .run(&["diff", "-U0", "HEAD", "--", path], None)?
            .lines()
        {
            if let Some(hunk) = text.strip_prefix("@@ -") {
                let start = hunk
                    .split_whitespace()
                    .nth(1)
                    .and_then(|added| added.strip_prefix('+'));
                if let Some(number) = start
                    .and_then(|s| s.split(',').next())
                    .and_then(|n| n.parse().ok())
                {
                    line = number;
                }
            } else if let Some(added) = text.strip_prefix('+')
                && !text.starts_with("+++")
            {
                let shown: String = added.chars().take(80).collect();
                tracing::warn!(%path, line, %shown, "co-store: dropped a change no co write committed");
                return Ok(());
            }
        }
        tracing::warn!(%path, "co-store: dropped a change no co write committed");
        Ok(())
    }
}
