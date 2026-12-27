//! co's last commit, kept as a ref of its own. Before a write, a branch head that differs from it is compared with it:
//! one that only added to the logs co appends to moves the mark and the write goes on; one that took lines from such a
//! log stops every write until the manager puts the branch back. A file co writes anew follows from the logs, so a
//! change of it loses nothing: co's own commit that never moved the mark rewrites one at each verdict.

use std::{
    fs,
    path::Path,
};

use co_core::{
    IfThere as _,
    RunError,
};

use super::{
    HEADS,
    Store,
    StoreError,
    writing::Kept,
};

/// The ref that names co's last commit of the store.
pub const MARK: &str = "refs/co/tasks";

/// What asks git where the branch and the mark stand.
pub(crate) const REFS: [&str; 4] = [
    "for-each-ref",
    "--format=%(refname) %(objectname)",
    MARK,
    HEADS,
];

impl Store {
    /// Commits what is staged with `message`, by the user as their own settings name them, and moves the mark to it. A
    /// name set in the repository's shared settings, which `git config` in any worktree writes, names nobody here.
    pub(crate) fn commit_staged(&self, message: &str) -> Result<(), StoreError> {
        let mut args: Vec<String> = Vec::new();
        for (key, value) in self.identity() {
            args.extend(["-c".to_owned(), format!("{key}={value}")]);
        }
        args.extend(["commit", "-q", "-m", message].map(str::to_owned));
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        self.run(&args, None)?;
        self.mark()
    }

    /// The user's name and address from their own settings, read once for this store; none where they set none.
    pub(crate) fn identity(&self) -> &[(&'static str, String)] {
        self.identity.get_or_init(|| {
            ["user.name", "user.email"]
                .into_iter()
                .filter_map(|key| {
                    let value =
                        self.run(&["config", "--global", "--get", key], None).ok()?;
                    let value = value.trim();
                    (!value.is_empty()).then(|| (key, value.to_owned()))
                })
                .collect()
        })
    }

    /// The commit that both the branch and the mark stand at; none where they part.
    pub(crate) fn marked(&self) -> Result<Option<String>, StoreError> {
        let folder = self.common_dir()?;
        let named = |name: &str| {
            fs::read_to_string(folder.join(name))
                .if_there()
                .map_err(|e| self.io(name, e))
        };
        let refs = match (named(HEADS)?, named(MARK)?) {
            (Some(branch), Some(mark)) => {
                [branch, mark].map(|commit| commit.trim().to_owned())
            }
            // git packed one of them.
            _ => {
                let refs = self.run(&REFS, None)?;
                let mut commits = refs.lines().filter_map(|line| line.split_once(' '));
                match (commits.next(), commits.next()) {
                    (Some((_, one)), Some((_, other))) => [one, other].map(str::to_owned),
                    _ => return Ok(None),
                }
            }
        };
        let [one, other] = refs;
        Ok((one == other).then_some(one))
    }

    /// Moves the mark to the branch's head: after each commit of co's.
    pub(crate) fn mark(&self) -> Result<(), StoreError> {
        self.run(&["update-ref", MARK, HEADS], None)?;
        Ok(())
    }

    /// The branch measured against the mark before a write, by what [`REFS`] answered. Without a mark, or with one that
    /// names no commit git has, the head is taken as co's.
    pub(crate) fn follow(&self, refs: &str) -> Result<(), StoreError> {
        let named = |name: &str| {
            refs.lines()
                .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
                .map(str::to_owned)
        };
        let (Some(head), mark) = (named(HEADS), named(MARK)) else {
            return Ok(());
        };
        let Some(mark) = mark else {
            return self.mark();
        };
        if head == mark {
            return Ok(());
        }
        if self
            .run(&["cat-file", "-e", &format!("{mark}^{{commit}}")], None)
            .is_err()
        {
            tracing::warn!(%mark, %head, "co-store: the mark names no commit; the branch's head is taken as co's");
            return self.mark();
        }
        match self.lost(&mark, &head)? {
            None => {
                tracing::warn!(%mark, %head, "co-store: the branch moved past co's last commit, losing nothing");
                self.mark()
            }
            Some(path) => {
                let author =
                    self.run(&["log", "-1", "--format=%an <%ae>", &head], None)?;
                Err(StoreError::Foreign {
                    head,
                    author: author.trim().to_owned(),
                    path,
                    mark,
                })
            }
        }
    }

    /// The first log co appends to that `head` holds less of than `mark` did: gone, or shorter or other at its start,
    /// unless its old text begins a file added since in its own folder, as a log renamed and begun anew leaves it. A file moved whole
    /// loses nothing, nor does a change of a file co writes anew from the logs.
    fn lost(&self, mark: &str, head: &str) -> Result<Option<String>, StoreError> {
        let changed = self.run(
            &[
                "diff-tree",
                "-r",
                "-z",
                "--find-renames=100%",
                "--name-status",
                mark,
                head,
            ],
            None,
        )?;
        let mut fields = changed.split('\0').filter(|field| !field.is_empty());
        let mut taken = Vec::new();
        let mut added = Vec::new();
        while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
            if status.starts_with('R') {
                fields.next();
                continue;
            }
            match (status, Store::kept(path)) {
                ("A", _) => added.push(path),
                (_, Some(Kept::Appended)) => taken.push((status, path)),
                (_, Some(Kept::Rewritten) | None) => {}
            }
        }
        for (status, path) in taken {
            let old = self.blob(mark, path)?;
            if status != "D" && self.blob(head, path)?.starts_with(&old) {
                continue;
            }
            // Logs roll over within their own folder: a file added elsewhere keeps nothing of this one.
            let folder = Path::new(path).parent();
            let mut kept = false;
            for new in added.iter().filter(|new| Path::new(new).parent() == folder) {
                if self.blob(head, new)?.starts_with(&old) {
                    kept = true;
                    break;
                }
            }
            if !kept {
                return Ok(Some(path.to_owned()));
            }
        }
        Ok(None)
    }

    /// The file at `path` as `commit` holds it.
    fn blob(&self, commit: &str, path: &str) -> Result<String, RunError> {
        self.run(&["cat-file", "blob", &format!("{commit}:{path}")], None)
    }
}
