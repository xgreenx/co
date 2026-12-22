//! test_review_pass.py's TreeDiffTest, and the commit reads `co pr diff` and `co verdict` make in a member's clone.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use co_fixtures::{Prepared, Suite};
use co_review::change::{ChangeError, Checkout, SinceError, SinceRead};

use crate::fixture::{Outcome, Tree};

/// The clone [`measured_under_the_caller_s_settings`] diffs, its `base..head`, and the file holding the diff's bytes
/// under no setting.
const CLONE: &str = "CO_REVIEW_TEST_CLONE";
const RANGE: &str = "CO_REVIEW_TEST_RANGE";
const PLAIN: &str = "CO_REVIEW_TEST_PLAIN";

/// A clone whose base commit holds a.txt and c.txt, and whose head changes a.txt, adds b.txt and deletes c.txt.
struct Clone {
    suite: Suite,
    base: String,
    head: String,
}

impl Clone {
    fn new() -> Outcome<Clone> {
        static SHA1: Prepared = Prepared::new("change-sha1", |path| Clone::fill(path, "sha1"));
        Clone::of(&SHA1)
    }

    /// The clone with its objects named by SHA-256.
    fn sha256() -> Outcome<Clone> {
        static SHA256: Prepared = Prepared::new("change-sha256", |path| Clone::fill(path, "sha256"));
        Clone::of(&SHA256)
    }

    fn of(prepared: &Prepared) -> Outcome<Clone> {
        let suite = Suite::open()?;
        let path = suite.root().join("clone");
        prepared.copy(&path)?;
        let commits = path.git(&["log", "--reverse", "--format=%H"])?;
        let (base, head) = commits.trim().split_once('\n').ok_or("two commits")?;
        Ok(Clone {
            suite,
            base: base.to_owned(),
            head: head.to_owned(),
        })
    }

    /// Commits the base and the head, the objects named by `format`'s hash.
    fn fill(path: &Path, format: &str) -> Outcome {
        path.git(&["init", "-q", "-b", "main", &format!("--object-format={format}")])?;
        path.put("a.txt", "one\n")?;
        path.put("c.txt", "gone\n")?;
        path.commit("the base")?;
        path.put("a.txt", "two\n")?;
        path.put("b.txt", "new\n")?;
        fs::remove_file(path.join("c.txt"))?;
        path.commit("the head")?;
        Ok(())
    }

    fn path(&self) -> PathBuf {
        self.suite.root().join("clone")
    }

    fn checkout(&self) -> Checkout {
        Checkout::at(self.path())
    }
}

/// test_no_attribute_of_the_clone_hides_a_file_s_text: a `-diff` attribute prints "Binary files
/// differ" in place of the text. Breaks: diff in the clone itself, and the tree's own `.gitattributes` hides it.
#[test]
fn no_attribute_of_the_clone_hides_a_file_s_text() -> Outcome {
    let c = Clone::new()?;
    let path = c.path();
    path.put(".gitattributes", "*.txt -diff\n")?;
    path.put("a.txt", "three\n")?;
    let head = path.commit("hide the text")?;
    path.git(&["config", "diff.external", "true"])?;
    let diff = String::from_utf8(c.checkout().tree_diff(&c.base, &head)?)?;
    assert!(!diff.contains("Binary files"), "{diff}");
    assert!(diff.contains("diff --git a/a.txt b/a.txt"), "{diff}");
    assert!(diff.contains("-one\n+three\n"), "{diff}");
    Ok(())
}

/// test_no_setting_of_the_caller_changes_the_bytes: `co pr diff --since` and `co verdict` measure one size, so two
/// members' settings must print the same diff. This binary runs [`measured_under_the_caller_s_settings`] under each
/// setting. Breaks: drop `GIT_CONFIG_GLOBAL`, and a global `core.quotePath` prints the name unquoted; keep the caller's
/// `GIT_*`, and its `GIT_CONFIG_COUNT` setting does; keep the caller's `GIT_*` and init the diff's repository without
/// the clone's `--object-format`, and its `GIT_DEFAULT_HASH` makes that repository SHA-256, which reads none of the
/// clone's objects; leave the diff's repository its attributes empty, and the caller's own attributes file names git's
/// builtin `tex` driver, whose hunk header drops `alpha`. A child that runs no test fails the parent.
#[test]
fn no_setting_of_the_caller_changes_the_bytes() -> Outcome {
    let c = Clone::new()?;
    let path = c.path();
    path.put("f.txt", "alpha\n1\n2\n3\n4\nfive\n")?;
    let base = path.commit("a hunk under a header")?;
    path.put("f.txt", "alpha\n1\n2\n3\n4\n5\n")?;
    path.put("\u{e9}.txt", "accent\n")?;
    let head = path.commit("a name git quotes")?;
    let plain = c.checkout().tree_diff(&base, &head)?;
    let text = String::from_utf8_lossy(&plain);
    assert!(text.contains(r#""b/\303\251.txt""#), "{text}");
    assert!(text.contains(" @@ alpha\n"), "{text}");
    let file = c.suite.root().join("plain.diff");
    fs::write(&file, &plain)?;
    let home = c.suite.root().join("home");
    fs::create_dir(&home)?;
    home.put(".gitconfig", "[core]\n\tquotePath = false\n")?;
    let xdg = c.suite.root().join("xdg");
    fs::create_dir_all(xdg.join("git"))?;
    xdg.put("git/attributes", "*.txt diff=tex\n")?;
    let settings: [Vec<(&str, OsString)>; 4] = [
        vec![("HOME", home.into_os_string())],
        vec![("XDG_CONFIG_HOME", xdg.into_os_string())],
        vec![
            ("GIT_CONFIG_COUNT", "1".into()),
            ("GIT_CONFIG_KEY_0", "core.quotePath".into()),
            ("GIT_CONFIG_VALUE_0", "false".into()),
        ],
        vec![("GIT_DEFAULT_HASH", "sha256".into())],
    ];
    for setting in settings {
        let run = Command::new(env::current_exe()?)
            .args(["change::measured_under_the_caller_s_settings", "--exact", "--ignored"])
            .env(CLONE, &path)
            .env(RANGE, format!("{base}..{head}"))
            .env(PLAIN, &file)
            .envs(setting.iter().map(|(name, value)| (name, value)))
            .output()?;
        let out = String::from_utf8_lossy(&run.stdout);
        assert!(run.status.success(), "{setting:?}: {}\n{out}", run.status);
        assert!(out.contains("1 passed"), "{setting:?}: the child ran no test\n{out}");
    }
    Ok(())
}

/// The half [`no_setting_of_the_caller_changes_the_bytes`] runs under each setting.
#[test]
#[ignore = "its parent test runs it under each setting"]
fn measured_under_the_caller_s_settings() -> Outcome {
    let range = env::var(RANGE)?;
    let (base, head) = range.split_once("..").ok_or("the range is base..head")?;
    let clone = env::var_os(CLONE).ok_or("the parent names the clone")?;
    let plain = fs::read(env::var_os(PLAIN).ok_or("the parent names the plain diff")?)?;
    assert_eq!(Checkout::at(clone).tree_diff(base, head)?, plain);
    Ok(())
}

/// A SHA-256 clone is diffed in a SHA-256 repository: one of the default SHA-1 format reads none of its objects. Break:
/// init the diff's repository without the clone's `--object-format`, and git refuses the objects it borrows.
#[test]
fn a_sha256_clone_is_measured_from_its_own_objects() -> Outcome {
    let c = Clone::sha256()?;
    assert_eq!(c.head.len(), 64);
    let diff = String::from_utf8(c.checkout().tree_diff(&c.base, &c.head)?)?;
    assert!(diff.contains("diff --git a/a.txt b/a.txt"), "{diff}");
    assert!(diff.contains("-one\n+two\n"), "{diff}");
    Ok(())
}

/// The clone's own settings and diff drivers reach a diff run in the clone, never the diff's repository. The case above
/// cannot show it: `--text` overrides `-diff` wherever git runs. Break: diff in the clone itself, and its
/// `core.quotePath` prints the name unquoted and its driver's `xfuncname` rewrites the hunk header.
#[test]
fn no_setting_of_the_clone_changes_the_bytes() -> Outcome {
    let c = Clone::new()?;
    let path = c.path();
    let lines: String = (1..=20).map(|n| format!("line {n}\n")).collect();
    path.put("long.txt", &lines)?;
    path.put("\u{e9}.txt", "accent\n")?;
    let from = path.commit("a long file and a name git quotes")?;
    path.put(".gitattributes", "*.txt diff=named\n")?;
    path.put("long.txt", &lines.replace("line 15\n", "changed\n"))?;
    path.put("\u{e9}.txt", "accent again\n")?;
    let to = path.commit("change both")?;
    path.git(&["config", "core.quotePath", "false"])?;
    path.git(&["config", "diff.named.xfuncname", "^(line 1)$"])?;
    let diff = String::from_utf8(c.checkout().tree_diff(&from, &to)?)?;
    assert!(diff.contains(r#""b/\303\251.txt""#), "{diff}");
    assert!(diff.contains("@@ -12,7 +12,7 @@ line 11\n"), "{diff}");
    Ok(())
}

/// test_a_merge_of_the_base_into_the_pr_s_files_stays_in_the_diff. Break: diff from the merge base
/// of the two heads, and main's line drops out.
#[test]
fn a_merge_of_the_base_into_the_pr_s_files_stays_in_the_diff() -> Outcome {
    let c = Clone::new()?;
    let path = c.path();
    path.git(&["checkout", "-q", "-b", "side", &c.base])?;
    path.put("a.txt", "one\nfrom main\n")?;
    path.git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "-qam",
        "main changes a PR file",
    ])?;
    path.git(&["checkout", "-q", "main"])?;
    // The merge conflicts on a.txt; the commit below resolves it.
    Command::new("git")
        .current_dir(&path)
        .args(["merge", "-q", "--no-edit", "side"])
        .output()?;
    path.put("a.txt", "two\nfrom main\n")?;
    path.git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "-qam",
        "merge main, both lines kept",
    ])?;
    let merged = path.git(&["rev-parse", "HEAD"])?;
    let diff = String::from_utf8(c.checkout().tree_diff(&c.head, &merged)?)?;
    assert!(diff.contains("+from main"), "{diff}");
    Ok(())
}

/// The diff names every file the head changes, added and deleted ones included, at full index.
#[test]
fn the_tree_diff_holds_each_changed_file() -> Outcome {
    let c = Clone::new()?;
    let diff = String::from_utf8(c.checkout().tree_diff(&c.base, &c.head)?)?;
    for file in ["a/a.txt b/a.txt", "a/b.txt b/b.txt", "a/c.txt b/c.txt"] {
        assert!(diff.contains(&format!("diff --git {file}")), "{file}: {diff}");
    }
    assert!(diff.contains("deleted file mode"), "{diff}");
    let shas = diff
        .lines()
        .filter_map(|line| line.strip_prefix("index "))
        .flat_map(|line| line.split([' ', '.']));
    assert!(shas.filter(|part| part.len() > 6).all(|sha| sha.len() == 40), "{diff}");
    Ok(())
}

/// A short or symbolic name resolves to the full sha; a commit the clone lacks is refused with the fetch to run.
#[test]
fn a_commit_resolves_in_full_or_is_refused() -> Outcome {
    let c = Clone::new()?;
    assert_eq!(c.checkout().resolve(&c.head[..7])?, c.head);
    assert_eq!(c.checkout().resolve("HEAD~1")?, c.base);
    let missing = "f".repeat(40);
    let refused = c.checkout().resolve(&missing);
    assert!(
        matches!(&refused, Err(ChangeError::Missing { commit, .. }) if *commit == missing),
        "{refused:?}"
    );
    let said = refused.err().map(|e| e.to_string()).unwrap_or_default();
    assert_eq!(
        said,
        format!("{} has no commit {missing}: fetch it first", c.path().display())
    );
    Ok(())
}

/// The merge base is where the head left the base's branch; two unrelated histories have none.
#[test]
fn the_merge_base_is_where_the_head_left_the_base() -> Outcome {
    let c = Clone::new()?;
    let path = c.path();
    path.git(&["checkout", "-q", "-b", "trunk", &c.base])?;
    path.put("d.txt", "on the base branch\n")?;
    let tip = path.commit("the base moves on")?;
    assert_eq!(c.checkout().merge_base(&tip, &c.head)?, c.base);
    path.git(&["checkout", "-q", "--orphan", "alone"])?;
    let alone = path.commit("no shared history")?;
    let refused = c.checkout().merge_base(&alone, &c.head);
    assert!(matches!(refused, Err(ChangeError::NoMergeBase { .. })), "{refused:?}");
    Ok(())
}

/// An older commit of the head's history is its ancestor; the head is not the base's, and a missing commit is none.
#[test]
fn ancestry_follows_the_history() -> Outcome {
    let c = Clone::new()?;
    assert!(c.checkout().ancestor(&c.base, &c.head)?);
    assert!(!c.checkout().ancestor(&c.head, &c.base)?);
    assert!(!c.checkout().ancestor(&"f".repeat(40), &c.head)?);
    Ok(())
}

/// The read since the head after the clone's head: one more commit on main.
impl Clone {
    fn later(&self) -> Outcome<String> {
        let path = self.path();
        path.put("a.txt", "two\nthree\n")?;
        path.commit("one more line")
    }
}

/// SinceRead's measure, the clone's half of `Company.since_read`: the tree diff from the reviewer's last head and the
/// PR's whole patch from where its head left the base. Break: measure the whole patch from the base tip, and a base
/// that moved on shrinks it to the PR's files against the new tip.
#[test]
fn a_since_read_measures_its_step_and_the_whole_patch_from_where_the_head_left_the_base() -> Outcome {
    let c = Clone::new()?;
    let later = c.later()?;
    let path = c.path();
    path.git(&["checkout", "-q", "-b", "trunk", &c.base])?;
    path.put("d.txt", &"on the base branch\n".repeat(50))?;
    let tip = path.commit("the base moves on")?;
    let read = SinceRead {
        role: "developer",
        since: &c.head,
        head: &later,
        base_sha: &tip,
    };
    let measured = c.checkout().measure(&read)?;
    assert_eq!(measured.size, c.checkout().tree_diff(&c.head, &later)?.len());
    assert_eq!(measured.whole, c.checkout().tree_diff(&c.base, &later)?.len());
    assert!(measured.size < measured.whole, "{measured:?}");
    Ok(())
}

/// A head the clone lacks is refused with the fetch that brings both heads and the base tip.
#[test]
fn a_since_read_of_a_commit_the_clone_lacks_names_the_fetch() -> Outcome {
    let c = Clone::new()?;
    let missing = "f".repeat(40);
    let read = SinceRead {
        role: "developer",
        since: &missing,
        head: &c.head,
        base_sha: &c.base,
    };
    let said = c
        .checkout()
        .measure(&read)
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    let clone = c.path().display().to_string();
    assert_eq!(
        said,
        format!(
            "{clone} has no commit {missing}: fetch it first: `git -C {clone} fetch origin {missing} {} {}`",
            c.head, c.base
        )
    );
    Ok(())
}

/// A last head the PR's head does not descend from, after a force-push, is refused: read the whole change.
#[test]
fn a_since_read_from_a_head_the_pr_left_is_refused() -> Outcome {
    let c = Clone::new()?;
    let path = c.path();
    path.git(&["checkout", "-q", "-b", "pushed-over", &c.base])?;
    path.put("e.txt", "a head the PR left\n")?;
    let left = path.commit("rewritten away")?;
    let read = SinceRead {
        role: "security-auditor",
        since: &left,
        head: &c.head,
        base_sha: &c.base,
    };
    let refused = c.checkout().measure(&read);
    assert!(matches!(refused, Err(SinceError::Unrelated { .. })), "{refused:?}");
    let said = refused.err().map(|e| e.to_string()).unwrap_or_default();
    assert_eq!(
        said,
        format!(
            "{left}, the head of your last security-auditor verdict, is no ancestor of {}: read the whole change",
            c.head
        )
    );
    Ok(())
}
