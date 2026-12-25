//! co's last commit, kept as a ref of its own. Before a write, a branch head that differs from it is compared with it:
//! one that only added to the files co writes moves the mark and the write goes on; one that took lines from a file
//! co only appends to, or changed a file co writes anew, stops every write until the manager puts the branch back.

use co_core::RunError;

use super::writing::Kept;
use super::{HEADS, Store, StoreError};

/// The ref that names co's last commit of the store.
pub const MARK: &str = "refs/co/tasks";

impl Store {
    /// Moves the mark to the branch's head: after each commit of co's.
    pub(crate) fn mark(&self) -> Result<(), StoreError> {
        self.run(&["update-ref", MARK, HEADS], None)?;
        Ok(())
    }

    /// The branch measured against the mark before a write. Without a mark, or with one that names no commit git
    /// has, the head is taken as co's.
    pub(crate) fn follow(&self) -> Result<(), StoreError> {
        let refs = self.run(
            &["for-each-ref", "--format=%(refname) %(objectname)", MARK, HEADS],
            None,
        )?;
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
                let author = self.run(&["log", "-1", "--format=%an <%ae>", &head], None)?;
                Err(StoreError::Foreign {
                    head,
                    author: author.trim().to_owned(),
                    path,
                    mark,
                })
            }
        }
    }

    /// The first file only co writes that `head` holds less of than `mark` did: gone, shorter or other at its start
    /// where co only appends, any change where co writes it anew. A file moved whole loses nothing.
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
        while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
            let moved = status.starts_with('R');
            if moved {
                fields.next();
            }
            let Some(kept) = Store::kept(path) else {
                continue;
            };
            let lost = match (status, kept) {
                ("A", _) => false,
                _ if moved => false,
                ("M" | "T", Kept::Appended) => !self.blob(head, path)?.starts_with(&self.blob(mark, path)?),
                _ => true,
            };
            if lost {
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
