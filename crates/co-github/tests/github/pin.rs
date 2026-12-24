//! A task's pin is read from origin's main branch, never from a tag or a local branch named like it.

use std::path::{Path, PathBuf};

use co_fixtures::github::Repo;
use co_fixtures::{Prepared, Suite};
use co_github::{Git, GitHubError, GitReads, PinState};

use crate::sha;

/// A clone whose HEAD is one commit ahead of origin's main, beside a second clone, `other`, at origin's main.
struct MergedPin {
    _suite: Suite,
    dir: PathBuf,
    clone: PathBuf,
    merged: String,
    unmerged: String,
}

impl MergedPin {
    fn new() -> Self {
        static PIN: Prepared = Prepared::new("merged-pin", |dir| {
            let clone = dir.join("clone");
            dir.run(&["init", "-q", "--bare", "-b", "main", "origin.git"]);
            dir.run(&["clone", "-q", "origin.git", "clone"]);
            clone.run(&["commit", "-q", "--allow-empty", "-m", "merged"]);
            clone.run(&["push", "-q", "origin", "HEAD:refs/heads/main"]);
            clone.run(&["commit", "-q", "--allow-empty", "-m", "unmerged"]);
            dir.run(&["clone", "-q", "origin.git", "other"]);
            for clone in [clone, dir.join("other")] {
                clone.run(&["remote", "set-url", "origin", "../origin.git"]);
            }
            Ok(())
        });
        let suite = Suite::open().expect("a folder");
        let dir = suite.root().join("pin");
        PIN.copy(&dir).expect("the origin and its clone");
        let clone = dir.join("clone");
        Self {
            merged: clone.run(&["rev-parse", "HEAD~"]),
            unmerged: clone.run(&["rev-parse", "HEAD"]),
            _suite: suite,
            dir,
            clone,
        }
    }

    fn commit(&self, cwd: &Path, text: &str) -> String {
        cwd.run(&["commit", "-q", "--allow-empty", "-m", text]);
        cwd.run(&["rev-parse", "HEAD"])
    }

    fn state(&self, commit: &str) -> PinState {
        Git::new("git")
            .pin_state(&self.clone, &sha(commit))
            .expect("a pin state")
    }
}

/// Break: `pin_state` reading `origin/main` as git resolves a short name, where a tag or a branch of that name wins.
#[test]
fn a_commit_is_merged_by_the_branch_alone() {
    let pin = MergedPin::new();
    for names in [&[][..], &["branch"], &["tag", "branch"]] {
        for name in names {
            pin.clone.run(&[name, "-f", "origin/main", &pin.unmerged]);
        }
        assert_eq!(pin.state(&pin.unmerged), PinState::Unmerged, "{names:?}");
        assert_eq!(pin.state(&pin.merged), PinState::Merged, "{names:?}");
    }
    assert_eq!(pin.state(&"f".repeat(40)), PinState::Unknown);
}

/// Break: the fetch before the second read dropped, or a fetch of `main` that a tag of that name answers.
#[test]
fn a_tag_named_main_on_origin_keeps_no_merged_commit_from_being_one() {
    let pin = MergedPin::new();
    let other = pin.dir.join("other");
    other.run(&["push", "-q", "origin", &format!("{}:refs/tags/main", pin.merged)]);
    let merge = || {
        let later = pin.commit(&other, "later");
        other.run(&["push", "-q", "origin", "HEAD:refs/heads/main"]);
        later
    };
    merge();
    let later = merge();
    assert_eq!(pin.state(&later), PinState::Merged);
}

/// Break: read a git that failed as a commit it does not know.
#[test]
fn a_folder_without_a_repository_tells_no_pin_state() {
    let pin = MergedPin::new();
    let told = Git::new("git").pin_state(&pin.dir, &sha(&pin.merged));
    assert!(matches!(told, Err(GitHubError::Failed { .. })), "{told:?}");
}
