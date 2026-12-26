//! A reviewed push between two local repositories: the commit is fetched from the author's clone, shown, and pushed
//! only on a call that names the digest of what was shown, as a fast-forward, then read back.

use std::fs;
use std::path::{Path, PathBuf};

use co_cli::cmd::company::{Landed, Landing, Pushing};
use co_core::Sha;
use co_fixtures::store::git;
use tempfile::TempDir;

/// A repository that stands for GitHub, with `main` of one commit, and the author's clone of it.
struct Pair {
    root: TempDir,
}

impl Pair {
    fn new() -> Pair {
        let pair = Pair {
            root: TempDir::new().expect("a folder"),
        };
        git(pair.root.path(), &["init", "-q", "--bare", "-b", "main", "remote"]);
        git(pair.root.path(), &["clone", "-q", "remote", "clone"]);
        pair.commit("README", "a\n");
        git(&pair.clone(), &["push", "-q", "origin", "HEAD:main"]);
        pair
    }

    fn remote(&self) -> PathBuf {
        self.root.path().join("remote")
    }

    fn clone(&self) -> PathBuf {
        self.root.path().join("clone")
    }

    /// Writes `text` to `path` in the clone and commits it; the commit.
    fn commit(&self, path: &str, text: &str) -> Sha {
        let file = self.clone().join(path);
        fs::create_dir_all(file.parent().expect("a folder")).expect("its folder");
        fs::write(&file, text).expect("the file");
        git(&self.clone(), &["add", "-A"]);
        git(&self.clone(), &["commit", "-q", "-m", path]);
        self.at(&self.clone(), "HEAD")
    }

    /// The commit `rev` names in `repo`.
    fn at(&self, repo: &Path, rev: &str) -> Sha {
        git(repo, &["rev-parse", rev]).trim().parse().expect("a commit")
    }

    /// The commit `branch` of the stand-in for GitHub holds; none without it.
    fn tip(&self, branch: &str) -> Option<String> {
        let told = git(&self.remote(), &["ls-remote", ".", &format!("refs/heads/{branch}")]);
        told.split_whitespace().next().map(str::to_owned)
    }

    /// Lands `sha` from the clone's `fix`, as a call with `seen` and `decided` does.
    fn land(&self, sha: &Sha, seen: Option<&str>, decided: bool) -> Result<Landed, String> {
        let pushing = Pushing::new(self.remote().display().to_string()).map_err(|e| e.to_string())?;
        let landing = Landing {
            from: &self.clone(),
            branch: "fix",
            trunk: "main",
            sha,
            seen,
            decided,
        };
        pushing.land(&landing).map_err(|e| e.to_string())
    }
}

/// Break: push on the first call, or past a digest of another change.
#[test]
fn a_new_branch_is_shown_from_where_it_leaves_main_then_pushed_on_its_digest() {
    let pair = Pair::new();
    git(&pair.clone(), &["switch", "-q", "-c", "fix"]);
    let sha = pair.commit(".github/workflows/ci.yml", "# checks\n");
    let Ok(Landed::Shown(shown)) = pair.land(&sha, None, false) else {
        panic!("shown")
    };
    assert_eq!(shown.base, pair.at(&pair.remote(), "main"));
    assert!(shown.diff.contains("+# checks"), "{}", shown.diff);
    assert!(matches!(
        pair.land(&sha, Some("0000000000000000"), false),
        Ok(Landed::Shown(_))
    ));
    assert_eq!(pair.tip("fix"), None);
    assert_eq!(pair.land(&sha, Some(&shown.digest()), false), Ok(Landed::Pushed));
    assert_eq!(pair.tip("fix"), Some(sha.to_string()));
}

/// Break: push with `+`, or leave out the check of the branch's commit.
#[test]
fn a_push_lands_only_as_a_fast_forward() {
    let pair = Pair::new();
    git(&pair.clone(), &["switch", "-q", "-c", "fix"]);
    pair.commit("a", "1\n");
    git(&pair.clone(), &["push", "-q", "origin", "fix"]);
    git(&pair.clone(), &["reset", "-q", "--hard", "main"]);
    let sha = pair.commit("b", "2\n");
    let refused = pair.land(&sha, None, false).expect_err("no fast-forward");
    assert!(refused.contains("lands only as a fast-forward"), "{refused}");
}

/// Break: let git follow renames.
#[test]
fn a_file_moved_under_github_shows_each_of_its_lines() {
    let pair = Pair::new();
    pair.commit("ci.yml", "on: push\n");
    git(&pair.clone(), &["push", "-q", "origin", "HEAD:main"]);
    git(&pair.clone(), &["switch", "-q", "-c", "fix"]);
    git(&pair.clone(), &["mv", "ci.yml", ".github/workflows/ci.yml"]);
    git(&pair.clone(), &["commit", "-q", "-m", "move"]);
    let sha = pair.at(&pair.clone(), "HEAD");
    let refused = pair.land(&sha, None, false).expect_err("a line no rule knows");
    assert!(refused.contains("+on: push"), "{refused}");
    assert!(matches!(pair.land(&sha, None, true), Ok(Landed::Shown(_))));
}

/// Break: hand the clone's name to git as it is given.
#[test]
fn a_clone_is_named_by_its_folder() {
    let pair = Pair::new();
    let sha = pair.at(&pair.clone(), "HEAD");
    let pushing = Pushing::new(pair.remote().display().to_string()).expect("a repository");
    let landing = Landing {
        from: Path::new("--upload-pack=touch x"),
        branch: "fix",
        trunk: "main",
        sha: &sha,
        seen: None,
        decided: false,
    };
    let refused = pushing.land(&landing).expect_err("no folder").to_string();
    assert!(refused.ends_with("is no folder."), "{refused}");
}
