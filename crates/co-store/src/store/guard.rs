//! The store's branch takes co's commits alone. A `reference-transaction` hook of its repository refuses any other
//! update of it: co runs each git of the store without hooks, so its own commits pass, and `CO_STORE_REPAIR` lets the
//! manager's repair through. co itself writes in no folder whose `.git` names another folder's work tree.

use std::{
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use crate::hooks::{
    Hook,
    HookFolder,
    Laying,
    Outside,
};
use co_core::{
    IfThere as _,
    Refusal,
    Repo,
    RunError,
    company::REPOSITORY,
};
use thiserror::Error;

use super::{
    BRANCH,
    ReadStore,
    StoreError,
};

/// The hook's second line, which begins with [`crate::hooks::MARK`].
const OURS: &str = "# Laid by co: the task store's branch takes co's own commits alone.";
/// The hook's file in the repository's hooks.
pub(crate) const HOOK: &str = "reference-transaction";

/// Why the hook was not laid.
#[derive(Debug, Error)]
pub(crate) enum Unlaid {
    /// git named no folder of the repository.
    #[error(transparent)]
    Git(#[from] RunError),
    /// The hook's file did not read or write.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// The settings send git for hooks outside the repository's own folder; the mark alone guards the branch.
    #[error("{0}; the mark alone guards the branch")]
    Outside(#[from] Outside),
}

impl ReadStore {
    /// Refuses `branch` of `repo` where it is the store's own: the hook guards the folders of this computer alone, and a
    /// push from another one, or a merge at GitHub, would write past it.
    pub fn is_not_on(repo: &Repo, branch: &str) -> Result<(), Refusal> {
        if repo.as_str() != REPOSITORY || branch != BRANCH {
            return Ok(());
        }
        Err(Refusal::new(format!(
            "branch {BRANCH} of {repo} holds the company's tasks, and `co` alone writes there: put the work on a branch of its own."
        )))
    }

    /// Lays the hook where it is missing or an older text of co's, once for this store. Someone else's hook stays, with a warning, and so
    /// does a hook that could not be laid: the store writes on, its next commit still checked against its logs.
    pub(crate) fn guard(&self) {
        self.guarded.get_or_init(|| {
            let laid = self.hooks_of(&self.root).and_then(|hooks| Ok(Self::lay(&hooks)?));
            if let Err(e) = laid {
                tracing::warn!(root = %self.root.display(), error = %e, "co-store: the branch's guard is not laid");
            }
        });
    }

    /// Refuses a folder whose `.git` names a work tree that git keeps for another folder: a copy made with the `.git`
    /// file in it, whose commits would land on the store's branch.
    pub(crate) fn own_tree(&self) -> Result<(), StoreError> {
        let link = self.root.join(".git");
        if link.is_dir() {
            return Ok(());
        }
        let folder = self.git_folder()?;
        let back = folder.join("gitdir");
        let Some(named) = fs::read_to_string(&back)
            .if_there()
            .map_err(|e| self.io(".git", e))?
        else {
            return Ok(());
        };
        let named = PathBuf::from(named.trim());
        let same = |a: &PathBuf, b: &PathBuf| {
            fs::canonicalize(a)
                .ok()
                .zip(fs::canonicalize(b).ok())
                .is_some_and(|(a, b)| a == b)
        };
        if same(&named, &link) {
            return Ok(());
        }
        Err(StoreError::Borrowed {
            root: self.root.clone(),
            store: named.parent().map_or(named.clone(), PathBuf::from),
        })
    }

    /// Where git looks for the hooks of the repository at `root`. co's own git sets the path to nothing on its command
    /// line, which is no setting of theirs.
    pub(crate) fn hooks_of(&self, root: &Path) -> Result<HookFolder, Unlaid> {
        let git = self.git_in(root);
        let common = git.run(&["rev-parse", "--git-common-dir"], None)?;
        let set = git.run(
            &["config", "--show-origin", "--get-all", "core.hooksPath"],
            None,
        )?;
        Ok(HookFolder::of(root, &common, &set)?)
    }

    /// Whether `hook` is a guard that co laid.
    pub(crate) fn is_guard(hook: &Hook) -> bool {
        hook.is_cos(&self::hook())
    }

    fn lay(hooks: &HookFolder) -> io::Result<()> {
        if let Laying::Someone(path) = hooks.lay(HOOK, &hook())? {
            tracing::warn!(path = %path.display(), "co-store: another reference-transaction hook stands, so the store's branch is not guarded");
        }
        Ok(())
    }
}

/// The variable that says why somebody writes the store past the daemon.
pub const REPAIR: &str = "CO_STORE_REPAIR";

/// The hook's text: in the state `prepared` it refuses an update of the store's branch unless [`REPAIR`] names
/// why. Plain shell, so a fetch in the checkout starts no co.
fn hook() -> String {
    format!(
        r#"#!/bin/sh
{OURS}
[ "$1" = prepared ] || exit 0
[ -n "${REPAIR}" ] && exit 0
while read -r old new ref; do
    [ "$ref" = "refs/heads/{BRANCH}" ] || continue
    now=$(git rev-parse -q --verify "$ref")
    [ "$new" = "$now" ] && continue
    case $new in *[!0]*) ;; *) [ "$old" = "$now" ] && grep -qsx "$now $ref" "$(git rev-parse --git-common-dir)/packed-refs" && continue ;; esac
    echo "refused: refs/heads/{BRANCH} is the company's task store, which only co writes." >&2
    echo "If this folder is a copy of the store, its .git names the real one: make a copy with 'co task copy <folder>'." >&2
    echo "The manager's repair runs with {REPAIR}=<why> in its environment." >&2
    exit 1
done
exit 0
"#
    )
}
