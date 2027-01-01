//! A session's work folder: removed with its worktrees, or refused with each repository's unsaved work named.

use std::{
    fs,
    os::unix::fs::{
        PermissionsExt,
        symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    process::Command,
};

use co_core::Realpath;
use co_fixtures::{
    AnySystem,
    Prepared,
    Program,
    Suite,
    github::Repo as _,
};
use co_roles::roles::{
    Folder,
    Folders,
    WorkError,
};
use regex::Regex;

use super::fixture::Outcome;

/// git and files in a folder of the test's.
trait Tree {
    /// Writes `file` and commits it with `text` as its content and subject; the commit.
    fn commit(&self, text: &str) -> Outcome<String>;

    /// Every path under this folder, links not followed and unreadable folders skipped, sorted.
    fn entries(&self) -> Vec<PathBuf>;

    /// The path as git takes it.
    fn arg(&self) -> String;
}

impl Tree for Path {
    fn commit(&self, text: &str) -> Outcome<String> {
        fs::write(self.join("file"), text)?;
        self.commit_paths(&["file"], text);
        Ok(self.head())
    }

    fn entries(&self) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for entry in fs::read_dir(self).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                found.extend(path.entries());
            }
            found.push(path);
        }
        found.sort();
        found
    }

    fn arg(&self) -> String {
        self.to_string_lossy().into_owned()
    }
}

static BENCH: Prepared = Prepared::new("bench", Bench::fill);

/// A company clone `repo` with a GitHub-like bare remote, and the work folder of session `dev`.
struct Bench {
    suite: Suite,
}

impl Bench {
    fn new() -> Outcome<Bench> {
        let bench = Bench {
            suite: Suite::open()?,
        };
        for (part, to) in [("repo", bench.repo()), ("remote.git", bench.remote())] {
            BENCH.copy_part(part, &to)?;
        }
        bench.repo().follow(&bench.remote());
        fs::create_dir_all(bench.mine())?;
        Ok(bench)
    }

    /// The company clone, its remote, and `clone`, a member's clone of the remote.
    fn fill(folder: &Path) -> Outcome {
        use co_fixtures::github::ORIGIN;
        let repo = folder.join("repo");
        repo.init("main");
        repo.commit("base")?;
        folder.run(&["clone", "-q", "--bare", "repo", "remote.git"]);
        repo.run(&["remote", "add", "origin", "../remote.git"]);
        repo.run(&["fetch", "-q"]);
        folder.run(&["clone", "-q", "remote.git", "clone"]);
        folder
            .join("remote.git")
            .run(&["remote", "remove", "origin"]);
        for clone in [repo, folder.join("clone")] {
            clone.run(&["remote", "set-url", "origin", ORIGIN]);
        }
        Ok(())
    }

    fn tmp(&self) -> PathBuf {
        self.suite.root().realpath()
    }

    fn work(&self) -> PathBuf {
        self.tmp().join("work")
    }

    fn mine(&self) -> PathBuf {
        self.work().join("dev")
    }

    fn repo(&self) -> PathBuf {
        self.tmp().join("repo")
    }

    fn remote(&self) -> PathBuf {
        self.tmp().join("remote.git")
    }

    /// A clone of the remote as the bench opened it, at `name` in the work folder.
    fn cloned(&self, name: &str) -> Outcome<PathBuf> {
        let path = self.mine().join(name);
        fs::create_dir_all(path.parent().ok_or("a folder above the clone")?)?;
        BENCH.copy_part("clone", &path)?;
        path.follow(&self.remote());
        Ok(path)
    }

    /// An empty repository at `at`.
    fn empty(at: &Path) {
        at.init("main");
    }

    /// `git clone <args>` of `of`, the remote when none, to `name` in the work folder.
    fn clone(&self, name: &str, args: &[&str], of: Option<&str>) -> Outcome<PathBuf> {
        let path = self.mine().join(name);
        let mut all = vec!["-c", "protocol.file.allow=always", "clone", "-q"];
        all.extend_from_slice(args);
        let (from, to) = (
            of.map_or_else(|| self.remote().arg(), str::to_owned),
            path.arg(),
        );
        all.extend([from.as_str(), to.as_str()]);
        self.tmp().run(&all);
        Ok(path)
    }

    /// Puts `repo`'s ref on the remote as a push would; the session's git guard judges every push.
    fn published(&self, repo: &Path, refspec: &str) -> Outcome {
        let (src, dst) = refspec.split_once(':').unwrap_or((refspec, refspec));
        self.remote()
            .run(&["fetch", "-q", &repo.arg(), &format!("+{src}:{dst}")]);
        Ok(())
    }

    /// Adds the submodule `lib` to the company clone's main and publishes it.
    fn with_submodule(&self) -> Outcome<PathBuf> {
        let sub = self.tmp().join("sub");
        Bench::empty(&sub);
        sub.commit("sub")?;
        let add = [
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            &sub.arg(),
            "lib",
        ];
        self.repo().run(&add);
        self.repo().commit("add lib")?;
        self.published(&self.repo(), "main")?;
        Ok(sub)
    }

    /// The work folder of `name`, as `co roles release` finds it.
    fn folder(&self, name: &str) -> Result<Folder<'static>, WorkError> {
        let folders = Folders {
            work: self.work(),
            runner: &AnySystem,
        };
        folders.of(&name.parse().expect("a member's name"))
    }

    /// Asserts that removing the folder names each reason, a pattern, and removes nothing; the refusal.
    fn refused(&self, why: &[&str]) -> Outcome<String> {
        let before = self.work().entries();
        let Err(refused) = self.folder("dev")?.remove() else {
            return Err("the folder was removed".into());
        };
        let text = refused.to_string();
        for reason in why {
            assert!(
                Regex::new(reason)?.is_match(&text),
                "{reason:?} not in:\n{text}"
            );
        }
        assert_eq!(self.work().entries(), before);
        Ok(text)
    }

    fn removed(&self) -> Outcome {
        assert_eq!(self.folder("dev")?.remove()?, Some(self.mine()));
        assert!(!self.mine().exists());
        Ok(())
    }

    /// A bare clone at `bare` with a commit no remote has and a config whose command writes the returned file.
    fn armed(&self, bare: &Path, remote: &str) -> Outcome<PathBuf> {
        let tmp = self.tmp();
        tmp.run(&[
            "clone",
            "-q",
            "--bare",
            "-o",
            remote,
            &self.remote().arg(),
            &bare.arg(),
        ]);
        let (ran, script) = (tmp.join("ran"), tmp.join("script"));
        script.script(&format!("#!/bin/sh\ntouch {}\nexit 1\n", ran.display()))?;
        let mine = bare.run(&["commit-tree", "-m", "mine", "main^{tree}"]);
        bare.run(&["update-ref", "refs/heads/main", &mine]);
        bare.run(&[
            "config",
            &format!("remote.{remote}.uploadpack"),
            &script.arg(),
        ]);
        bare.run(&["pack-refs", "--all"]);
        // git tracks no empty folder
        fs::write(bare.join("refs/.keep"), "")?;
        Ok(ran)
    }
}

#[test]
fn release_removes_the_work_folder_and_unregisters_its_worktrees() -> Outcome {
    let b = Bench::new()?;
    b.repo().run(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        &b.mine().join("wt").arg(),
    ]);
    fs::write(b.mine().join("notes.txt"), "scratch")?;
    b.removed()?;
    assert!(
        !b.repo()
            .run(&["worktree", "list"])
            .contains(&b.mine().arg())
    );
    assert_eq!(b.folder("dev")?.remove()?, None);
    Ok(())
}

#[test]
fn a_link_is_refused() -> Outcome {
    let b = Bench::new()?;
    symlink(b.repo(), b.work().join("linked"))?;
    let refused = b
        .folder("linked")
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(refused.contains("is a link"), "{refused:?}");
    assert!(b.repo().exists());
    Ok(())
}

#[test]
fn a_clone_with_an_initialised_submodule_and_a_folder_that_is_a_worktree_are_removed()
-> Outcome {
    let b = Bench::new()?;
    b.with_submodule()?;
    let clone = b.clone("repo", &["--recurse-submodules"], None)?;
    assert!(clone.join("lib/.git").is_file());
    b.removed()?;
    b.repo()
        .run(&["worktree", "add", "-q", "--detach", &b.mine().arg()]);
    b.removed()?;
    assert!(
        !b.repo()
            .run(&["worktree", "list"])
            .contains(&b.mine().arg())
    );
    Ok(())
}

#[test]
fn each_clone_worktree_and_submodule_with_unsaved_work_is_named_and_nothing_goes()
-> Outcome {
    let b = Bench::new()?;
    b.with_submodule()?;
    b.cloned("a/ahead")?.commit("mine")?;
    fs::write(b.cloned("dirty")?.join("file"), "edited")?;
    fs::write(b.cloned("new")?.join("the notes"), "untracked")?;
    let stash = b.cloned("stashed")?;
    fs::write(stash.join("file"), "later")?;
    stash.run(&["stash", "-q"]);
    b.clone("deep", &["--recurse-submodules"], None)?
        .join("lib")
        .commit("in the submodule")?;
    let branch = b.cloned("branch")?;
    branch.run(&["checkout", "-q", "-b", "topic"]);
    branch.commit("on a branch not checked out")?;
    branch.run(&["checkout", "-q", "main"]);
    branch.run(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        &b.mine().join("detached").arg(),
    ]);
    b.mine().join("detached").commit("no branch")?;
    b.repo().run(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        &b.mine().join("outside").arg(),
    ]);
    let lost = b.mine().join("outside").commit("nothing but this HEAD")?;
    fs::write(b.cloned("broken")?.join(".git/index"), "no index")?;
    fs::create_dir(b.mine().join("zz-gone"))?;
    fs::write(b.mine().join("zz-gone/.git"), "gitdir: /nowhere\n")?;
    let outside = format!("  outside: 1 unpushed, the newest {}", &lost[..7]);
    let text = b.refused(&[
        "  a/ahead: 1 unpushed, the newest [0-9a-f]+ on refs/heads/main",
        "  dirty: 1 changed or untracked:  M file",
        r"  new: 1 changed or untracked: \?\? the notes",
        "  stashed: 1 stashed",
        "  deep/lib: 1 unpushed",
        "  (branch|detached): 2 unpushed",
        &outside,
        "broken: git status: ",
        "zz-gone: git rev-parse: ",
    ])?;
    assert!(!text.contains("stashed: 1 changed"));
    assert!(!Regex::new("(stashed|dirty|new): .*unpushed")?.is_match(&text));
    // A clone and its worktree share their refs.
    assert_eq!(text.matches("2 unpushed").count(), 1);
    Ok(())
}

/// Break: ask for the changed files with a git that follows the clone's settings.
#[test]
fn a_filter_that_a_clone_names_does_not_start() -> Outcome {
    let b = Bench::new()?;
    let clone = b.cloned("filtered")?;
    let (program, ran) = (b.tmp().join("filter"), b.tmp().join("ran"));
    program.script(&format!("#!/bin/sh\ntouch '{}'\ncat\n", ran.display()))?;
    clone.run(&["config", "filter.mark.clean", &program.arg()]);
    fs::write(clone.join(".gitattributes"), "* filter=mark\n")?;
    // As long as the committed content: git asks a filter only where the lengths agree.
    fs::write(clone.join("file"), "edit")?;
    b.refused(&["  filtered: 2 changed or untracked:  M file"])?;
    assert!(!ran.exists());
    Ok(())
}

#[test]
fn a_clone_nested_in_an_ignored_folder_and_a_bare_clone_are_checked() -> Outcome {
    let b = Bench::new()?;
    let outer = b.cloned("outer")?;
    fs::write(outer.join(".git/info/exclude"), "target/\n")?;
    let inner = b.cloned("outer/target/inner")?;
    inner.commit("hidden")?;
    b.refused(&["  outer/target/inner: 1 unpushed"])?;
    b.published(&inner, "main")?;
    let bare = b.clone("bare.git", &["--bare"], None)?;
    let tree = bare.run(&["rev-parse", "main^{tree}"]);
    let sha = bare.run(&["commit-tree", "-m", "bare", "-p", "main", &tree]);
    bare.run(&["update-ref", "refs/heads/topic", &sha]);
    b.refused(&["  bare.git: 1 unpushed"])?;
    b.published(&bare, "topic")?;
    b.removed()
}

#[test]
fn a_build_tools_cache_is_not_looked_into() -> Outcome {
    let b = Bench::new()?;
    let checkout = b.cloned("cargo/git/checkouts/lib")?;
    fs::write(checkout.join(".cargo-ok"), "")?;
    b.refused(&["  cargo/git/checkouts/lib: 1 changed"])?;
    let tag = b.mine().join("cargo/git/CACHEDIR.TAG");
    fs::write(&tag, "no signature")?;
    b.refused(&["  cargo/git/checkouts/lib: 1 changed"])?;
    fs::write(
        &tag,
        "Signature: 8a477f597d28d172789f06886806bc55\n# created by cargo",
    )?;
    let mine = b.cloned("mine")?;
    fs::copy(&tag, mine.join("CACHEDIR.TAG"))?;
    b.refused(&[r"  mine: 1 changed or untracked: \?\? CACHEDIR.TAG"])?;
    fs::remove_file(mine.join("CACHEDIR.TAG"))?;
    b.removed()
}

#[test]
fn a_commit_the_remote_has_under_a_tag_or_a_pull_requests_head_is_pushed() -> Outcome {
    let b = Bench::new()?;
    let clone = b.cloned("repo")?;
    clone.run(&["checkout", "-q", "-b", "merged"]);
    clone.commit("squashed into main since")?;
    b.published(&clone, "merged:refs/pull/1/head")?;
    b.removed()?;
    let clone = b.cloned("repo")?;
    clone.run(&["checkout", "-q", "--detach"]);
    clone.commit("released")?;
    clone.run(&["tag", "v1"]);
    b.refused(&["  repo: 1 unpushed"])?;
    b.published(&clone, "refs/tags/v1")?;
    b.removed()
}

#[test]
fn a_commit_a_shallow_clone_fetched_by_its_sha_is_not_unpushed() -> Outcome {
    let b = Bench::new()?;
    let old = b.repo().head();
    b.repo().commit("next")?;
    b.published(&b.repo(), "main")?;
    let url = format!("file://{}", b.remote().display());
    let clone = b.clone("repo", &["--depth=1"], Some(&url))?;
    clone.run(&["fetch", "-q", "--depth=1", "origin", &old]);
    clone.run(&["checkout", "-q", "--detach", &old]);
    clone.commit("mine")?;
    b.refused(&["  repo: 1 unpushed"])?;
    clone.run(&["checkout", "-q", "--detach", &old]);
    b.removed()
}

#[test]
fn a_worktree_of_a_bare_repository_outside_is_unregistered() -> Outcome {
    let b = Bench::new()?;
    let bare = b.tmp().join("bare.git");
    b.tmp()
        .run(&["clone", "-q", "--bare", &b.remote().arg(), &bare.arg()]);
    bare.run(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        &b.mine().join("wt").arg(),
    ]);
    b.removed()?;
    assert!(!bare.run(&["worktree", "list"]).contains(&b.mine().arg()));
    Ok(())
}

#[test]
fn a_remote_that_does_not_answer_is_named_and_no_remote_at_all_is_unpushed() -> Outcome {
    let b = Bench::new()?;
    let clone = b.cloned("repo")?;
    clone.commit("mine")?;
    fs::rename(b.remote(), b.tmp().join("moved.git"))?;
    b.refused(&["  repo: 1 unpushed, .*; origin did not answer"])?;
    clone.run(&["remote", "remove", "origin"]);
    b.refused(&["  repo: 2 unpushed, the newest [0-9a-f]+ on refs/heads/main$"])?;
    Ok(())
}

#[test]
fn a_remote_inside_the_folder_goes_with_it() -> Outcome {
    let b = Bench::new()?;
    let bare = b.clone("bare.git", &["--bare"], None)?;
    let clone = b.clone("clone", &[], Some(&bare.arg()))?;
    clone.commit("pushed beside it only")?;
    bare.run(&["fetch", "-q", &clone.arg(), "main:main"]);
    clone.run(&["fetch", "-q"]);
    b.refused(&["  bare.git: 1 unpushed", "  clone: 2 unpushed"])?;
    clone.run(&["remote", "add", "far", &b.remote().arg()]);
    b.published(&clone, "main")?;
    b.removed()
}

#[test]
fn a_repository_outside_keeps_its_own_branches_and_stashes() -> Outcome {
    let b = Bench::new()?;
    let other = b.tmp().join("other");
    b.repo().run(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "another-members",
        &other.arg(),
    ]);
    other.commit("another member's")?;
    fs::write(other.join("file"), "theirs")?;
    other.run(&["stash", "-q"]);
    b.repo().run(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "mine",
        &b.mine().join("wt").arg(),
    ]);
    b.mine().join("wt").commit("stays on the branch there")?;
    b.removed()?;
    assert_eq!(
        b.repo().run(&["log", "-1", "--format=%s", "mine"]),
        "stays on the branch there"
    );
    Ok(())
}

#[test]
fn a_worktree_outside_the_folder_or_a_locked_one_in_it_is_refused() -> Outcome {
    let b = Bench::new()?;
    let clone = b.cloned("repo")?;
    let elsewhere = b.tmp().join("elsewhere");
    clone.run(&["worktree", "add", "-q", "--detach", &elsewhere.arg()]);
    b.repo().run(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        "--lock",
        &b.mine().join("wt").arg(),
    ]);
    let outside = format!(
        "  repo: its worktree {} is outside the folder",
        regex::escape(&elsewhere.arg())
    );
    b.refused(&[&outside, "  wt: a locked worktree"])?;
    fs::remove_dir_all(&elsewhere)?;
    b.repo()
        .run(&["worktree", "unlock", &b.mine().join("wt").arg()]);
    b.removed()
}

#[test]
fn worktrees_one_inside_another_are_both_unregistered() -> Outcome {
    let b = Bench::new()?;
    b.repo().run(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        &b.mine().join("wt").arg(),
    ]);
    fs::write(b.repo().join(".git/info/exclude"), "inner/\n")?;
    b.repo().run(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        &b.mine().join("wt/inner").arg(),
    ]);
    b.removed()?;
    assert!(
        !b.repo()
            .run(&["worktree", "list"])
            .contains(&b.mine().arg())
    );
    Ok(())
}

#[test]
fn a_submodule_of_a_worktree_goes_with_it_and_its_commits_are_checked() -> Outcome {
    let b = Bench::new()?;
    let sub = b.tmp().join("sub");
    Bench::empty(&sub);
    sub.commit("sub")?;
    b.repo().run(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "-q",
        &sub.arg(),
        "lib",
    ]);
    b.repo()
        .run(&["config", "-f", ".gitmodules", "submodule.lib.ignore", "all"]);
    b.repo().run(&["add", ".gitmodules"]);
    b.repo().commit("add lib")?;
    let wt = b.mine().join("wt");
    b.repo()
        .run(&["worktree", "add", "-q", "--detach", &wt.arg()]);
    wt.run(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "update",
        "-q",
        "--init",
    ]);
    wt.join("lib").run(&["checkout", "-q", "--detach"]);
    let moved = wt.join("lib").commit("in the submodule")?;
    let newest = format!("  wt/lib: 1 unpushed, the newest {}", &moved[..7]);
    b.refused(&["  wt: 1 changed or untracked:  M lib", &newest])?;
    sub.run(&["fetch", "-q", &wt.join("lib").arg(), "HEAD:refs/heads/kept"]);
    wt.run(&["checkout", "-q", "--recurse-submodules", "-f"]);
    wt.run(&["submodule", "update", "-q", "--force"]);
    b.removed()
}

#[test]
fn a_submodules_commits_are_checked_once_its_work_tree_is_gone() -> Outcome {
    let b = Bench::new()?;
    b.with_submodule()?;
    let clone = b.clone("repo", &["--recurse-submodules"], None)?;
    let wt = b.mine().join("wt");
    b.repo()
        .run(&["worktree", "add", "-q", "--detach", &wt.arg()]);
    wt.run(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "update",
        "-q",
        "--init",
    ]);
    for tree in [&clone, &wt] {
        tree.join("lib").run(&["checkout", "-q", "-b", "topic"]);
        tree.join("lib").commit("on a branch")?;
        tree.run(&["submodule", "deinit", "-q", "-f", "lib"]);
    }
    let modules = b.repo().join(".git/worktrees/wt/modules/lib");
    let outside = format!("  {}: 1 unpushed", regex::escape(&modules.arg()));
    b.refused(&["  repo/.git/modules/lib: 1 unpushed", &outside])?;
    for module in [clone.join(".git/modules/lib"), modules] {
        module.run(&[
            "--git-dir=.",
            "update-ref",
            "refs/remotes/origin/kept",
            "topic",
        ]);
    }
    b.removed()
}

#[test]
fn a_worktree_inside_a_bare_clone_or_a_git_folder_is_checked() -> Outcome {
    let b = Bench::new()?;
    let (bare, clone) = (b.clone("bare.git", &["--bare"], None)?, b.cloned("clone")?);
    bare.run(&["worktree", "add", "-q", "wt", "main"]);
    clone.run(&["worktree", "add", "-q", "--detach", ".git/wt"]);
    let project = b.mine().join("project");
    b.tmp().run(&[
        "clone",
        "-q",
        "--bare",
        &b.remote().arg(),
        &project.join(".git").arg(),
    ]);
    project.join(".git").run(&[
        "worktree",
        "add",
        "-q",
        &project.join("main").arg(),
        "main",
    ]);
    let trees = [bare.join("wt"), clone.join(".git/wt"), project.join("main")];
    for tree in &trees {
        fs::write(tree.join("new"), "untracked")?;
    }
    let lines: Vec<String> = ["bare.git/wt", "clone/.git/wt", "project/main"]
        .iter()
        .map(|tree| format!("  {tree}: 1 changed or untracked: .. new"))
        .collect();
    b.refused(&lines.iter().map(String::as_str).collect::<Vec<_>>())?;
    for tree in &trees {
        fs::remove_file(tree.join("new"))?;
    }
    b.removed()
}

/// Git removes no locked worktree. Break: remove a worktree through its repository where the folder holds that too.
#[test]
fn a_locked_worktree_goes_with_its_clone_in_the_folder() -> Outcome {
    let b = Bench::new()?;
    let wt = b.mine().join("wt");
    b.cloned("clone")?
        .run(&["worktree", "add", "-q", "--detach", "--lock", &wt.arg()]);
    b.removed()
}

/// Break: look at the submodules of every repository whose git folder is outside, a worktree or not.
#[test]
fn a_submodule_in_a_git_folder_outside_that_stays_is_not_checked() -> Outcome {
    let b = Bench::new()?;
    b.with_submodule()?;
    let kept = b.tmp().join("kept.git");
    let separate = format!("--separate-git-dir={}", kept.arg());
    let clone = b.clone("clone", &["--recurse-submodules", &separate], None)?;
    clone.join("lib").commit("in the submodule")?;
    clone.run(&["submodule", "deinit", "-q", "-f", "lib"]);
    b.removed()?;
    assert!(kept.join("modules/lib").exists());
    Ok(())
}

#[test]
fn a_copied_worktree_is_refused_before_anything_goes() -> Outcome {
    let b = Bench::new()?;
    for name in ["a", "b"] {
        b.repo().run(&[
            "worktree",
            "add",
            "-q",
            "--detach",
            &b.mine().join(name).arg(),
        ]);
    }
    fs::rename(b.mine().join("b"), b.mine().join("z"))?;
    let copied = format!(
        "  z: a copied or moved worktree of {}: git worktree repair",
        regex::escape(&b.repo().join(".git").arg())
    );
    b.refused(&[&copied])?;
    b.mine().join("z").run(&["worktree", "repair"]);
    b.removed()
}

#[test]
fn untracked_files_count_where_status_hides_them() -> Outcome {
    let b = Bench::new()?;
    let clone = b.cloned("repo")?;
    clone.run(&["config", "status.showUntrackedFiles", "no"]);
    fs::write(clone.join("new"), "untracked")?;
    b.refused(&["  repo: 1 changed or untracked: .. new"])?;
    Ok(())
}

#[test]
fn a_relative_remote_inside_the_folder_goes_with_it() -> Outcome {
    let b = Bench::new()?;
    let bare = b.clone("bare.git", &["--bare"], None)?;
    let clone = b.cloned("clone")?;
    clone.run(&["remote", "set-url", "origin", "../bare.git"]);
    clone.commit("pushed beside it only")?;
    bare.run(&["fetch", "-q", &clone.arg(), "main:main"]);
    clone.run(&["fetch", "-q"]);
    b.refused(&["  clone: 2 unpushed"])?;
    Ok(())
}

#[test]
fn a_head_only_a_tag_outside_holds_stays_there() -> Outcome {
    let b = Bench::new()?;
    let tree = b.mine().join("wt");
    b.repo()
        .run(&["worktree", "add", "-q", "--detach", &tree.arg()]);
    tree.commit("tagged")?;
    b.refused(&["  wt: 1 unpushed"])?;
    tree.run(&["tag", "kept"]);
    b.removed()
}

#[test]
fn a_worktree_with_no_commit_yet_has_none_unpushed() -> Outcome {
    let b = Bench::new()?;
    b.repo().run(&[
        "worktree",
        "add",
        "-q",
        "--orphan",
        "-b",
        "fresh",
        &b.mine().join("wt").arg(),
    ]);
    b.removed()
}

#[test]
fn a_folder_that_cannot_be_read_is_refused() -> Outcome {
    let b = Bench::new()?;
    let hidden = b.mine().join("hidden");
    fs::create_dir(&hidden)?;
    fs::set_permissions(&hidden, fs::Permissions::from_mode(0o000))?;
    let refused = b.refused(&["hidden cannot be read: Permission denied"]);
    fs::set_permissions(&hidden, fs::Permissions::from_mode(0o700))?;
    refused.map(drop)
}

#[test]
fn another_machines_url_is_a_remote_and_a_file_url_inside_the_folder_is_not() -> Outcome {
    for url in [
        "https://example.invalid/repo.git",
        "git@example.invalid:repo.git",
    ] {
        let b = Bench::new()?;
        b.cloned("clone")?
            .run(&["remote", "set-url", "origin", url]);
        b.removed()?;
    }
    let b = Bench::new()?;
    let bare = b.clone("bare.git", &["--bare"], None)?;
    let clone = b.cloned("clone")?;
    clone.run(&[
        "remote",
        "set-url",
        "origin",
        &format!("file://{}", bare.display()),
    ]);
    b.refused(&["  clone: 1 unpushed"])?;
    Ok(())
}

#[test]
fn a_bare_repository_a_clone_tracks_is_that_clones_files() -> Outcome {
    let b = Bench::new()?;
    let ran = b.armed(&b.repo().join("fixture"), "origin")?;
    b.repo().run(&["add", "-f", "fixture"]);
    b.repo().commit("a bare repository as files")?;
    b.published(&b.repo(), "main")?;
    let clone = b.clone("repo", &[], None)?;
    assert!(clone.join("fixture/HEAD").exists());
    // Clones the walk meets before it, in whatever order it lists them.
    fs::write(clone.join(".git/info/exclude"), "inner*/\n")?;
    let url = format!("file://{}", b.remote().display());
    for i in 0..5 {
        b.tmp().run(&[
            "clone",
            "-q",
            "--depth=1",
            &url,
            &clone.join(format!("inner{i}")).arg(),
        ]);
    }
    b.removed()?;
    assert!(!ran.exists());
    Ok(())
}

#[test]
fn after_a_worktree_inside_a_git_folder_a_tracked_bare_repository_is_still_files()
-> Outcome {
    let b = Bench::new()?;
    let ran = b.armed(&b.repo().join("0/fixture"), "origin")?;
    // Some the walk meets after `.git`, in whatever order it lists them.
    for i in 1..8 {
        let to = b.repo().join(i.to_string());
        let copied = Command::new("cp")
            .arg("-R")
            .arg(b.repo().join("0"))
            .arg(&to)
            .status()?;
        assert!(copied.success());
    }
    let mut add = vec!["add".to_owned(), "-f".to_owned()];
    add.extend((0..8).map(|i| i.to_string()));
    b.repo()
        .run(&add.iter().map(String::as_str).collect::<Vec<_>>());
    b.repo().commit("bare repositories as files")?;
    b.published(&b.repo(), "main")?;
    b.clone("repo", &[], None)?
        .run(&["worktree", "add", "-q", "--detach", ".git/wt"]);
    b.removed()?;
    assert!(!ran.exists());
    Ok(())
}

#[test]
fn a_bare_repository_in_an_unpacked_tree_runs_no_command_of_its_config() -> Outcome {
    let b = Bench::new()?;
    for remote in ["origin", "a.url"] {
        let ran = b.armed(&b.mine().join("package/fixture"), remote)?;
        b.refused(&[&format!(
            "  .*package/fixture: its config sets remote.{remote}.uploadpack: "
        )])?;
        assert!(!ran.exists());
        fs::remove_dir_all(b.mine().join("package"))?;
    }
    b.clone("bare.git", &["--bare"], None)?;
    b.removed()
}

#[test]
fn a_cloned_tree_that_looks_bare_is_not_opened_in_place_of_a_broken_clone() -> Outcome {
    let b = Bench::new()?;
    let ran = b.armed(&b.mine().join("repo"), "origin")?;
    fs::create_dir(b.mine().join("repo/.git"))?;
    b.refused(&["repo: git rev-parse: "])?;
    assert!(!ran.exists());
    Ok(())
}

/// co-cli's roles tests run the variable half.
#[test]
fn no_parent_folder_names_another_repository() -> Outcome {
    let b = Bench::new()?;
    let clone = b.cloned("repo")?;
    fs::remove_dir_all(clone.join(".git"))?;
    fs::create_dir(clone.join(".git"))?;
    Bench::empty(&b.work());
    b.refused(&["repo: git rev-parse: "])?;
    Ok(())
}

/// The branch's file in the repository outside is damaged, and its last commit holds no file, so `git status` is clean.
/// Break: take a HEAD that git cannot read for a branch without a commit.
#[test]
fn a_worktree_whose_head_git_cannot_read_is_refused() -> Outcome {
    let b = Bench::new()?;
    let tree = b.mine().join("wt");
    b.repo()
        .run(&["worktree", "add", "-q", "-b", "mine", &tree.arg()]);
    tree.run(&["rm", "-q", "-r", "."]);
    tree.run(&["commit", "-q", "-m", "no file left"]);
    fs::write(b.repo().join(".git/refs/heads/mine"), "damaged\n")?;
    b.refused(&["wt: git branch: fatal: "])?;
    Ok(())
}
