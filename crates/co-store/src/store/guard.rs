//! The store's branch takes co's commits alone. A `reference-transaction` hook of its repository refuses any other
//! update of it: co runs each git of the store without hooks, so its own commits pass, and `CO_STORE_REPAIR` lets the
//! manager's repair through. co itself writes in no folder whose `.git` names another folder's work tree.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use co_core::{IfThere as _, RunError};
use thiserror::Error;

use super::{BRANCH, ReadStore, StoreError};

/// The first line after the shebang of each text of the hook that co lays; another text is someone else's.
const OURS: &str = "# Laid by co: the task store's branch takes co's own commits alone.";
/// The hook's file in the repository's hooks.
const HOOK: &str = "reference-transaction";

/// Why the hook was not laid.
#[derive(Debug, Error)]
enum Unlaid {
    /// git named no folder of the repository.
    #[error(transparent)]
    Git(#[from] RunError),
    /// The hook's file did not read or write.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// The settings send git for hooks outside the repository's own folder: into a work tree, whose files a write
    /// would commit, or to a folder that other repositories share, whose branches of the store's name it would refuse.
    #[error("git looks for hooks in {0}, outside the repository's own folder; the mark alone guards the branch")]
    Outside(PathBuf),
}

impl ReadStore {
    /// Lays the hook where it is missing or an older text of co's, once for this store. Someone else's hook stays, with a warning, and so
    /// does a hook that could not be laid: the store writes on, its next commit still checked against its logs.
    pub(crate) fn guard(&self) {
        self.guarded.get_or_init(|| {
            let laid = self.hooks().and_then(|hooks| Ok(Self::lay(&hooks)?));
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
        let Some(named) = fs::read_to_string(&back).if_there().map_err(|e| self.io(".git", e))? else {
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

    /// Where git looks for the repository's hooks: `core.hooksPath` as the repository's or the user's settings give
    /// it, read against the store's work tree, else the `hooks` of the folder its work trees share. A path outside that
    /// folder is refused. co's own git sets the path to nothing on its command line, which is no setting of theirs.
    fn hooks(&self) -> Result<PathBuf, Unlaid> {
        let common = self
            .root
            .join(self.run(&["rev-parse", "--git-common-dir"], None)?.trim());
        let set = self.run(&["config", "--show-origin", "--get-all", "core.hooksPath"], None)?;
        let named = set
            .lines()
            .filter(|line| !line.starts_with("command line:"))
            .filter_map(|line| line.split_once('\t'))
            .next_back();
        let Some((_, path)) = named else {
            return Ok(common.join("hooks"));
        };
        let hooks = self.root.join(path.trim());
        let within = |folder: &Path| fs::canonicalize(folder).ok();
        let found = within(&hooks).or_else(|| {
            let name = hooks.file_name()?;
            Some(within(hooks.parent()?)?.join(name))
        });
        match (found, within(&common)) {
            (Some(found), Some(common)) if found.starts_with(&common) => Ok(found),
            _ => Err(Unlaid::Outside(hooks)),
        }
    }

    fn lay(hooks: &Path) -> io::Result<()> {
        let path = hooks.join(HOOK);
        let text = hook();
        let standing = fs::read_to_string(&path).if_there()?;
        match standing {
            Some(standing) if standing == text => return Ok(()),
            Some(standing) if !standing.lines().nth(1).is_some_and(|line| line == OURS) => {
                tracing::warn!(path = %path.display(), "co-store: another reference-transaction hook stands, so the store's branch is not guarded");
                return Ok(());
            }
            _ => {}
        }
        fs::create_dir_all(hooks)?;
        let laying = hooks.join(format!(".{HOOK}.co"));
        fs::write(&laying, text)?;
        fs::set_permissions(&laying, fs::Permissions::from_mode(0o755))?;
        fs::rename(&laying, &path)
    }
}

/// The hook's text: in the state `prepared` it refuses an update of the store's branch unless `CO_STORE_REPAIR` names
/// why. Plain shell, so a fetch in the checkout starts no co.
fn hook() -> String {
    format!(
        r#"#!/bin/sh
{OURS}
[ "$1" = prepared ] || exit 0
[ -n "$CO_STORE_REPAIR" ] && exit 0
while read -r old new ref; do
    [ "$ref" = "refs/heads/{BRANCH}" ] || continue
    now=$(git rev-parse -q --verify "$ref")
    [ "$new" = "$now" ] && continue
    case $new in *[!0]*) ;; *) [ "$old" = "$now" ] && grep -qsx "$now $ref" "$(git rev-parse --git-common-dir)/packed-refs" && continue ;; esac
    echo "refused: refs/heads/{BRANCH} is the company's task store, which only co writes." >&2
    echo "If this folder is a copy of the store, its .git names the real one: make a copy with 'co task copy <folder>'." >&2
    echo "The manager's repair runs with CO_STORE_REPAIR=<why> in its environment." >&2
    exit 1
done
exit 0
"#
    )
}
