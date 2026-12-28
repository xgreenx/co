//! The diff between two trees, and the commit reads `co pr diff` and `co verdict` make in a member's clone.

use std::{
    env,
    ffi::OsString,
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
};

use co_fixtures::{
    Prepared,
    Suite,
    github::{
        FakeGitHub,
        Repo as _,
        TRUNK,
    },
    store::command,
    tasks::commit_id,
};
use co_github::{
    FetchLogin,
    Source,
};
use co_review::change::{
    AtHand,
    ChangeError,
    Checkout,
    SinceError,
    SinceRead,
};

use crate::fixture::{
    Outcome,
    Tree,
};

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
        static SHA1: Prepared =
            Prepared::new("change-sha1", |path| Clone::fill(path, "sha1"));
        Clone::of(&SHA1)
    }

    /// The clone with its objects named by SHA-256.
    fn sha256() -> Outcome<Clone> {
        static SHA256: Prepared =
            Prepared::new("change-sha256", |path| Clone::fill(path, "sha256"));
        Clone::of(&SHA256)
    }

    fn of(prepared: &Prepared) -> Outcome<Clone> {
        let suite = Suite::open()?;
        let path = suite.root().join("clone");
        prepared.copy(&path)?;
        let commits = path.run(&["log", "--reverse", "--format=%H"]);
        let (base, head) = commits.trim().split_once('\n').ok_or("two commits")?;
        Ok(Clone {
            suite,
            base: base.to_owned(),
            head: head.to_owned(),
        })
    }

    /// Commits the base and the head, the objects named by `format`'s hash.
    fn fill(path: &Path, format: &str) -> Outcome {
        path.run(&[
            "init",
            "-q",
            "-b",
            "main",
            &format!("--object-format={format}"),
        ]);
        path.put("a.txt", "one\n")?;
        path.put("c.txt", "gone\n")?;
        path.commit_all("the base");
        path.put("a.txt", "two\n")?;
        path.put("b.txt", "new\n")?;
        fs::remove_file(path.join("c.txt"))?;
        path.commit_all("the head");
        Ok(())
    }

    fn path(&self) -> PathBuf {
        self.suite.root().join("clone")
    }

    fn checkout(&self) -> Checkout {
        Checkout::at(self.path())
    }
}

/// A `-diff` attribute prints "Binary files
/// differ" in place of the text. Breaks: diff in the clone itself, and the tree's own `.gitattributes` hides it.
#[test]
fn no_attribute_of_the_clone_hides_a_file_s_text() -> Outcome {
    let c = Clone::new()?;
    let path = c.path();
    path.put(".gitattributes", "*.txt -diff\n")?;
    path.put("a.txt", "three\n")?;
    let head = path.commit_all("hide the text");
    path.run(&["config", "diff.external", "true"]);
    let diff = String::from_utf8(c.checkout().tree_diff(&c.base, &head)?)?;
    assert!(!diff.contains("Binary files"), "{diff}");
    assert!(diff.contains("diff --git a/a.txt b/a.txt"), "{diff}");
    assert!(diff.contains("-one\n+three\n"), "{diff}");
    Ok(())
}

/// `co pr diff --since` and `co verdict` measure one size, so two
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
    let base = path.commit_all("a hunk under a header");
    path.put("f.txt", "alpha\n1\n2\n3\n4\n5\n")?;
    path.put("\u{e9}.txt", "accent\n")?;
    let head = path.commit_all("a name git quotes");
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
            .args([
                "change::measured_under_the_caller_s_settings",
                "--exact",
                "--ignored",
            ])
            .env(CLONE, &path)
            .env(RANGE, format!("{base}..{head}"))
            .env(PLAIN, &file)
            .envs(setting.iter().map(|(name, value)| (name, value)))
            .output()?;
        let out = String::from_utf8_lossy(&run.stdout);
        assert!(run.status.success(), "{setting:?}: {}\n{out}", run.status);
        assert!(
            out.contains("1 passed"),
            "{setting:?}: the child ran no test\n{out}"
        );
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
    let from = path.commit_all("a long file and a name git quotes");
    path.put(".gitattributes", "*.txt diff=named\n")?;
    path.put("long.txt", &lines.replace("line 15\n", "changed\n"))?;
    path.put("\u{e9}.txt", "accent again\n")?;
    let to = path.commit_all("change both");
    path.run(&["config", "core.quotePath", "false"]);
    path.run(&["config", "diff.named.xfuncname", "^(line 1)$"]);
    let diff = String::from_utf8(c.checkout().tree_diff(&from, &to)?)?;
    assert!(diff.contains(r#""b/\303\251.txt""#), "{diff}");
    assert!(diff.contains("@@ -12,7 +12,7 @@ line 11\n"), "{diff}");
    Ok(())
}

/// A merge of the base into the pr's files stays in the diff. Break: diff from the merge base
/// of the two heads, and main's line drops out.
#[test]
fn a_merge_of_the_base_into_the_pr_s_files_stays_in_the_diff() -> Outcome {
    let c = Clone::new()?;
    let path = c.path();
    path.run(&["checkout", "-q", "-b", "side", &c.base]);
    path.put("a.txt", "one\nfrom main\n")?;
    path.run(&["commit", "-qam", "main changes a PR file"]);
    path.run(&["checkout", "-q", "main"]);
    // The merge conflicts on a.txt; the commit below resolves it.
    command(&path)
        .args(["merge", "-q", "--no-edit", "side"])
        .output()?;
    path.put("a.txt", "two\nfrom main\n")?;
    path.run(&["commit", "-qam", "merge main, both lines kept"]);
    let merged = path.head();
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
        assert!(
            diff.contains(&format!("diff --git {file}")),
            "{file}: {diff}"
        );
    }
    assert!(diff.contains("deleted file mode"), "{diff}");
    let shas = diff
        .lines()
        .filter_map(|line| line.strip_prefix("index "))
        .flat_map(|line| line.split([' ', '.']));
    assert!(
        shas.filter(|part| part.len() > 6)
            .all(|sha| sha.len() == 40),
        "{diff}"
    );
    Ok(())
}

/// A short or symbolic name resolves to the full sha; a commit the clone lacks is refused with the fetch to run, by a
/// diff too. Break: let git name the commit it can't find.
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
        format!(
            "{} has no commit {missing}: fetch it first",
            c.path().display()
        )
    );
    for (base, head) in [(&missing, &c.head), (&c.base, &missing)] {
        let refused = c.checkout().tree_diff(base, head);
        assert_eq!(refused.err().map(|e| e.to_string()), Some(said.clone()));
    }
    Ok(())
}

/// The merge base is where the head left the base's branch; two unrelated histories have none.
#[test]
fn the_merge_base_is_where_the_head_left_the_base() -> Outcome {
    let c = Clone::new()?;
    let path = c.path();
    path.run(&["checkout", "-q", "-b", "trunk", &c.base]);
    path.put("d.txt", "on the base branch\n")?;
    let tip = path.commit_all("the base moves on");
    assert_eq!(c.checkout().merge_base(&tip, &c.head)?, c.base);
    path.run(&["checkout", "-q", "--orphan", "alone"]);
    let alone = path.commit_all("no shared history");
    let refused = c.checkout().merge_base(&alone, &c.head);
    assert!(
        matches!(refused, Err(ChangeError::NoMergeBase { .. })),
        "{refused:?}"
    );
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
        Ok(path.commit_all("one more line"))
    }
}

/// SinceRead's measure, the clone's half of `Company.since_read`: the tree diff from the reviewer's last head and the
/// PR's whole patch from where its head left the base. Break: measure the whole patch from the base tip, and a base
/// that moved on shrinks it to the PR's files against the new tip.
#[test]
fn a_since_read_measures_its_step_and_the_whole_patch_from_where_the_head_left_the_base()
-> Outcome {
    let c = Clone::new()?;
    let later = c.later()?;
    let path = c.path();
    path.run(&["checkout", "-q", "-b", "trunk", &c.base]);
    path.put("d.txt", &"on the base branch\n".repeat(50))?;
    let tip = path.commit_all("the base moves on");
    let read = SinceRead {
        role: &"developer".into(),
        since: &commit_id(&c.head),
        head: &commit_id(&later),
        base_sha: &commit_id(&tip),
        read_on: Some(&commit_id(&c.base)),
    };
    let measured = c.checkout().measure(&read)?;
    assert_eq!(measured.step.diff, c.checkout().tree_diff(&c.head, &later)?);
    assert_eq!(
        measured.whole,
        c.checkout().tree_diff(&c.base, &later)?.len()
    );
    assert!(measured.step.diff.len() < measured.whole, "{measured:?}");
    Ok(())
}

/// A PR whose reviewer read `head`: `main` is the PR's branch and `trunk` its base, which has moved on.
impl Clone {
    /// Commits `text` as `name` on the base's branch, and the base's tip after it.
    fn trunk(&self, name: &str, text: &str) -> Outcome<String> {
        let path = self.path();
        path.run(&["checkout", "-q", "-B", "trunk", &self.base]);
        path.put(name, text)?;
        let tip = path.commit_all("the base moves on");
        path.run(&["checkout", "-q", "main"]);
        Ok(tip)
    }

    /// Merges `other` into the PR, with `name` left holding `text` in the merge commit; the PR's head after it.
    fn merge(&self, other: &str, name: &str, text: &str) -> Outcome<String> {
        let path = self.path();
        // It may conflict: the commit below settles it.
        command(&path)
            .args(["merge", "-q", "--no-ff", "--no-commit", other])
            .output()?;
        path.put(name, text)?;
        Ok(path.commit_all("merge the base"))
    }

    /// The step to `head` as a reviewer of the PR's first head reads it, the base's tip at `tip`.
    fn step(
        &self,
        head: &str,
        tip: &str,
    ) -> Outcome<(Option<String>, Vec<String>, String)> {
        let read = SinceRead {
            role: &"developer".into(),
            since: &commit_id(&self.head),
            head: &commit_id(head),
            base_sha: &commit_id(tip),
            read_on: Some(&commit_id(&self.base)),
        };
        let step = self.checkout().measure(&read)?.step;
        Ok((step.merged, step.files, String::from_utf8(step.diff)?))
    }

    /// The whole difference between the reviewer's head and `head`, as `step` gives it.
    fn unmerged(&self, head: &str) -> Outcome<(Option<String>, Vec<String>, String)> {
        let checkout = self.checkout();
        let diff = checkout.tree_diff(&self.head, head)?;
        Ok((
            None,
            checkout.files(&self.head, head)?,
            String::from_utf8(diff)?,
        ))
    }
}

/// Break: start each step at the reviewer's last head.
#[test]
fn a_step_leaves_out_what_a_merge_of_the_base_brought() -> Outcome {
    let c = Clone::new()?;
    let tip = c.trunk("d.txt", "on the base\n")?;
    c.merge(&tip, "d.txt", "on the base\n")?;
    let head = c.later()?;
    let (merged, files, diff) = c.step(&head, &tip)?;
    assert_eq!((merged, files), (Some(tip), vec!["a.txt".to_owned()]));
    assert!(
        diff.contains("+three\n") && !diff.contains("on the base"),
        "{diff}"
    );
    Ok(())
}

/// Break: diff from the merge commit in place of git's own merge.
#[test]
fn a_step_shows_a_line_the_merge_commit_added() -> Outcome {
    let c = Clone::new()?;
    let tip = c.trunk("d.txt", "on the base\n")?;
    let head = c.merge(&tip, "d.txt", "on the base\nslipped in\n")?;
    let (_, files, diff) = c.step(&head, &tip)?;
    assert_eq!(files, ["d.txt"]);
    assert!(
        diff.contains("+slipped in\n") && !diff.contains("+on the base"),
        "{diff}"
    );
    Ok(())
}

/// Break: take the tree git writes with conflict markers.
#[test]
fn a_merge_that_conflicts_leaves_the_step_whole() -> Outcome {
    let c = Clone::new()?;
    let tip = c.trunk("a.txt", "one\nfrom the base\n")?;
    let head = c.merge(&tip, "a.txt", "two\nfrom the base\n")?;
    assert_eq!(c.step(&head, &tip)?, c.unmerged(&head)?);
    Ok(())
}

/// A PR's own attributes could settle a conflict without a word. Break: drop `merge` from `Merging::ATTRIBUTES`.
#[test]
fn no_attribute_settles_a_conflict() -> Outcome {
    let c = Clone::new()?;
    let tip = c.trunk("a.txt", "one\nfrom the base\n")?;
    let head = c.merge(&tip, "a.txt", "two\none\nfrom the base\n")?;
    c.path()
        .put(".git/info/attributes", "*.txt merge=union\n")?;
    c.path().put(".gitattributes", "*.txt merge=union\n")?;
    assert_eq!(c.step(&head, &tip)?, c.unmerged(&head)?);
    Ok(())
}

/// Lines of a branch that never reached the base were read by nobody. Break: take the merge commit's second parent for
/// the base's.
#[test]
fn a_merge_of_another_branch_leaves_the_step_whole() -> Outcome {
    let c = Clone::new()?;
    let other = c.trunk("d.txt", "on no base\n")?;
    let head = c.merge(&other, "d.txt", "on no base\n")?;
    let step = c.step(&head, &c.base)?;
    assert!(step.2.contains("+on no base\n"), "{}", step.2);
    assert_eq!(step, c.unmerged(&head)?);
    Ok(())
}

/// The clone here lost the file both sides changed, as it was before. Break: pass git's failure on.
#[test]
fn a_merge_git_cannot_make_leaves_the_step_whole() -> Outcome {
    let c = Clone::new()?;
    let path = c.path();
    let lines =
        |first: &str, last: &str| format!("{first}\n{}{last}\n", "between\n".repeat(20));
    path.run(&["checkout", "-q", "--detach", &c.base]);
    path.put("e.txt", &lines("one", "one"))?;
    let fork = path.commit_all("the fork");
    path.put("e.txt", &lines("one", "the base"))?;
    let tip = path.commit_all("the base moves on");
    path.run(&["checkout", "-q", "--detach", &fork]);
    path.put("e.txt", &lines("the PR", "one"))?;
    let read = path.commit_all("the PR");
    path.run(&["merge", "-q", "--no-edit", &tip]);
    let head = path.head();
    let since = SinceRead {
        role: &"developer".into(),
        since: &commit_id(&read),
        head: &commit_id(&head),
        base_sha: &commit_id(&tip),
        read_on: Some(&commit_id(&fork)),
    };
    assert_eq!(c.checkout().measure(&since)?.step.merged, Some(tip));
    let blob = path.run(&["rev-parse", &format!("{fork}:e.txt")]);
    let (folder, file) = blob.trim().split_at(2);
    fs::remove_file(path.join(".git/objects").join(folder).join(file))?;
    let step = c.checkout().measure(&since)?.step;
    assert_eq!(
        (step.merged, step.diff),
        (None, c.checkout().tree_diff(&read, &head)?)
    );
    Ok(())
}

/// A commit that the clone lacks is read beside it: the clone gets no object, and its hooks and its address of the origin
/// have no say. Breaks: fetch into the clone; fetch the history that it holds too; fetch from its `origin`; or do either
/// for a clone of another repository.
#[test]
fn what_a_clone_lacks_is_fetched_beside_it() -> Outcome {
    let c = Clone::new()?;
    let github = c.suite.root().join("github");
    let public = github.join("acme/tool.git");
    fs::create_dir_all(github.join("acme"))?;
    c.path().copy_to(&public);
    public.put("a.txt", "three\n")?;
    let next = commit_id(&public.commit_all("the next head"));
    public.run(&["config", "uploadpack.allowAnySHA1InWant", "true"]);
    public.copy_to(&github.join("acme/other.git"));

    let hook = c.path().join(".git/hooks/reference-transaction");
    fs::create_dir_all(c.path().join(".git/hooks"))?;
    fs::write(&hook, "#!/bin/sh\ntouch \"$(dirname \"$0\")/ran\"\n")?;
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755))?;
    c.path().run(&[
        "config",
        "remote.origin.url",
        "https://github.com/acme/tool.git",
    ]);
    let elsewhere = format!(
        "url.file://{}/.insteadOf",
        c.suite.root().join("elsewhere").display()
    );
    c.path().run(&[
        "config",
        &elsewhere,
        &format!("file://{}/", github.display()),
    ]);

    let source = Source {
        address: format!("file://{}/", github.display()),
        protocol: "file",
        login: FetchLogin::Nobody,
        checkouts: Default::default(),
    };
    let base = commit_id(&c.base);
    let read = |repo: &str| -> Outcome<AtHand> {
        Ok(AtHand::of(
            c.checkout(),
            &source,
            &repo.parse()?,
            &[&next, &base],
        ))
    };
    let beside = read("acme/tool")?;
    let changed = beside.checkout().tree_diff(&c.head, next.as_str())?;
    assert!(String::from_utf8(changed)?.contains("-two\n+three\n"));
    // The commit, its folder and its one new file: what the clone holds is not fetched again.
    let brought = beside.checkout().path().run(&["count-objects", "-v"]);
    assert!(brought.contains("\nin-pack: 3\n"), "{brought}");
    assert!(matches!(
        c.checkout().resolve(next.as_str()),
        Err(ChangeError::Missing { .. })
    ));
    assert!(
        !hook.with_file_name("ran").exists(),
        "a hook of the clone ran"
    );

    assert_eq!(read("acme/other")?.checkout(), &c.checkout());

    let folder = c.suite.root().join("no-clone");
    fs::create_dir(&folder)?;
    let other = "acme/other".parse()?;
    let anywhere = |folder: &Path, kept: Option<&Path>, commit: &co_core::Sha| {
        let kept = kept.map(Checkout::at);
        AtHand::anywhere(
            Checkout::at(folder),
            kept,
            &source,
            &other,
            &[commit, &base],
        )
    };
    let brings = |folder: &Path, kept: Option<&Path>| -> Outcome<String> {
        let read = anywhere(folder, kept, &next)?;
        let changed = read.checkout().tree_diff(c.base.as_str(), next.as_str())?;
        assert!(String::from_utf8(changed)?.contains("+three\n"));
        Ok(read.checkout().path().run(&["count-objects", "-v"]))
    };
    let whole = brings(&folder, None)?;
    assert_eq!(
        brings(&c.path(), None)?,
        whole,
        "a clone of another repository"
    );
    let beside = brings(&folder, Some(&c.path()))?;
    assert!(beside.contains("\nin-pack: 3\n"), "{beside}");
    assert!(
        fs::read_dir(&folder)?.next().is_none(),
        "nothing is written there"
    );
    assert_eq!(c.path().run(&["remote"]), "origin");
    let holds = anywhere(&c.path(), None, &commit_id(&c.head))?;
    assert_eq!(holds.checkout(), &c.checkout());
    assert!(anywhere(&folder, None, &commit_id(&"f".repeat(40))).is_err());

    // A copy that names no origin says for itself which repository it is of.
    c.path().run(&["remote", "remove", "origin"]);
    let tool = "acme/tool".parse()?;
    let of_copy =
        |commit| AtHand::of_copy(c.checkout(), &source, &tool, &[commit, &base]);
    assert!(of_copy(&next)?.checkout().resolve(next.as_str()).is_ok());
    assert!(of_copy(&commit_id(&"f".repeat(40))).is_err());
    Ok(())
}

/// Break: tell of a clone, which may be a folder that is gone by then.
#[test]
fn a_since_read_of_a_commit_that_is_lacking_names_it() -> Outcome {
    let c = Clone::new()?;
    let missing = "f".repeat(40);
    let read = SinceRead {
        role: &"developer".into(),
        since: &commit_id(&missing),
        head: &commit_id(&c.head),
        base_sha: &commit_id(&c.base),
        read_on: Some(&commit_id(&c.base)),
    };
    let said = c
        .checkout()
        .measure(&read)
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert_eq!(
        said,
        format!("the commits at hand lack {missing}, which that verdict read")
    );
    Ok(())
}

/// A last head the PR's head does not descend from, after a force-push, is refused: read the whole change.
#[test]
fn a_since_read_from_a_head_the_pr_left_is_refused() -> Outcome {
    let c = Clone::new()?;
    let path = c.path();
    path.run(&["checkout", "-q", "-b", "pushed-over", &c.base]);
    path.put("e.txt", "a head the PR left\n")?;
    let left = path.commit_all("rewritten away");
    let read = SinceRead {
        role: &"security-auditor".into(),
        since: &commit_id(&left),
        head: &commit_id(&c.head),
        base_sha: &commit_id(&c.base),
        read_on: Some(&commit_id(&c.base)),
    };
    let refused = c.checkout().measure(&read);
    assert!(
        matches!(refused, Err(SinceError::Unrelated { .. })),
        "{refused:?}"
    );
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

/// A since-read goes on only from a verdict whose base the PR's base holds. Break: measure without `read_on`.
#[test]
fn a_read_since_a_verdict_on_another_base_is_refused() -> Outcome {
    let c = Clone::new()?;
    let tip = c.trunk("d.txt", "on the base\n")?;
    let head = c.later()?;
    let (base, first) = (commit_id(&c.base), commit_id(&c.head));
    let since = |read_on| {
        let read = SinceRead {
            role: &"developer".into(),
            since: &first,
            head: &commit_id(&head),
            base_sha: &commit_id(&tip),
            read_on,
        };
        c.checkout().measure(&read)
    };
    assert!(since(Some(&base)).is_ok());
    assert!(matches!(
        since(Some(&first)),
        Err(SinceError::OtherBase { .. })
    ));
    assert!(matches!(since(None), Err(SinceError::OtherBase { .. })));
    Ok(())
}

/// The base took in the commit that was read. Break: read on from there, and the reader sees none of the change.
#[test]
fn a_read_since_a_head_that_the_base_took_in_is_refused() -> Outcome {
    let c = Clone::new()?;
    let (base, first) = (commit_id(&c.base), commit_id(&c.head));
    let read = SinceRead {
        role: &"developer".into(),
        since: &first,
        head: &commit_id(&c.later()?),
        base_sha: &first,
        read_on: Some(&base),
    };
    let refused = c.checkout().measure(&read);
    assert!(
        matches!(refused, Err(SinceError::MovedBase { .. })),
        "{refused:?}"
    );
    Ok(())
}

/// Breaks: list the files as the clone's settings, its `.gitmodules` or `git replace` have them; or quote a name.
#[test]
fn each_file_of_a_change_is_listed_by_its_name() -> Outcome {
    let c = Clone::new()?;
    let path = c.path();
    path.put(
        ".gitmodules",
        "[submodule \"lib\"]\n\tpath = lib\n\turl = ../lib\n\tignore = all\n",
    )?;
    path.put("a\"b.txt", "quoted\n")?;
    path.run(&["add", ".gitmodules", "a\"b.txt"]);
    let lib = |commit: &str| {
        let entry = format!("160000,{commit},lib");
        path.run(&["update-index", "--add", "--cacheinfo", &entry]);
        path.run(&["commit", "-q", "-m", "lib"]);
        path.run(&["rev-parse", "HEAD"]).trim().to_owned()
    };
    let first = lib(&c.base);
    let second = lib(&c.head);
    let files = |from: &str, to: &str| c.checkout().files(from, to);
    assert_eq!(files(&c.head, &first)?, [".gitmodules", "a\"b.txt", "lib"]);
    assert_eq!(files(&first, &second)?, ["lib"]);
    path.run(&["replace", &second, &first]);
    assert_eq!(files(&first, &second)?, ["lib"]);
    Ok(())
}

/// Whoever opens a request may have written the branch it goes into. Break: take the marks of any base.
#[test]
fn only_the_default_branch_says_what_is_generated() -> Outcome {
    let c = Clone::new()?;
    let path = c.path();
    path.run(&["checkout", "-q", "--detach", &c.base]);
    path.put(".gitattributes", "*.txt linguist-generated\n")?;
    let tip = commit_id(&path.commit_all("the marks"));
    let nowhere = Source {
        address: String::new(),
        protocol: "file",
        login: FetchLogin::Nobody,
        checkouts: Default::default(),
    };
    let repo = "acme/tool".parse()?;
    let shown = |base: &str| -> Outcome<Vec<u8>> {
        let clone = AtHand::of(c.checkout(), &nowhere, &repo, &[&tip]).marked_for(
            &FakeGitHub::default(),
            &repo,
            (base, Some(&tip)),
        );
        Ok(clone.checkout().tree_diff(&c.base, &c.head)?)
    };
    assert!(shown(TRUNK)?.is_empty());
    assert_eq!(shown("theirs")?, c.checkout().tree_diff(&c.base, &c.head)?);
    Ok(())
}

/// Break: name each generated file for git to leave out, however many they are.
#[test]
fn of_very_many_generated_files_each_is_shown() -> Outcome {
    let c = Clone::new()?;
    let path = c.path();
    path.run(&["checkout", "-q", "main"]);
    path.put(".gitattributes", "made/* linguist-generated\n")?;
    fs::create_dir(path.join("made"))?;
    let base = path.commit_all("the marks");
    let left_out = |files: usize| -> Outcome<(usize, usize)> {
        for number in 0..files {
            fs::write(path.join(format!("made/{number}")), "one\n")?;
        }
        let head = path.commit_all(&format!("{files} files"));
        let read = SinceRead {
            role: &"developer".into(),
            since: &commit_id(&base),
            head: &commit_id(&head),
            base_sha: &commit_id(&base),
            read_on: Some(&commit_id(&base)),
        };
        let marked = c.checkout().marked(Some(commit_id(&head)));
        let step = marked.measure(&read)?.step;
        let diff = String::from_utf8(step.diff)?;
        Ok((step.generated.len(), diff.matches("diff --git").count()))
    };
    assert_eq!(left_out(1000)?, (1000, 0));
    assert_eq!(left_out(1001)?, (0, 1001));
    Ok(())
}

/// A deleted file has no size, and a `*` in a name stands for itself. Breaks: count a deletion as a file that is shown;
/// give git the name without `literal`.
#[test]
fn a_generated_file_is_left_out_whatever_its_name_and_its_end() -> Outcome {
    let c = Clone::new()?;
    let path = c.path();
    path.run(&["checkout", "-q", "main"]);
    fs::create_dir(path.join("made"))?;
    path.put(
        ".gitattributes",
        "made/\"[*]\".json linguist-generated\nc.txt linguist-generated\n",
    )?;
    path.put("made/\"*\".json", "one\n")?;
    path.put("made/\"shown\".json", "two\n")?;
    let head = path.commit_all("the marks and three files");
    let read = SinceRead {
        role: &"developer".into(),
        since: &commit_id(&c.base),
        head: &commit_id(&head),
        base_sha: &commit_id(&c.base),
        read_on: Some(&commit_id(&c.base)),
    };
    let marked = c.checkout().marked(Some(commit_id(&head)));
    let step = marked.measure(&read)?.step;
    let named: Vec<String> = step.generated.iter().map(ToString::to_string).collect();
    assert_eq!(named, ["c.txt, deleted", "made/\"*\".json, 4 bytes"]);
    let diff = String::from_utf8(step.diff)?;
    assert!(
        diff.contains(r#"b/made/\"shown\".json"#) && diff.contains("b/b.txt"),
        "{diff}"
    );
    assert!(
        !diff.contains("a/c.txt b/") && !diff.contains(r#"b/made/\"*"#),
        "{diff}"
    );
    assert_eq!(step.files, marked.files(&c.base, &head)?);
    Ok(())
}

/// Break: leave out by its path alone, and what now lies below that path is neither shown nor named.
#[test]
fn a_file_below_the_path_of_a_generated_one_is_shown() -> Outcome {
    let c = Clone::new()?;
    let path = c.path();
    path.run(&["checkout", "-q", "main"]);
    path.put(".gitattributes", "made.json linguist-generated\n")?;
    path.put("made.json", "[]\n")?;
    let base = path.commit_all("the marks and a generated file");
    fs::remove_file(path.join("made.json"))?;
    fs::create_dir(path.join("made.json"))?;
    path.put("made.json/evil.rs", "hidden words\n")?;
    let head = path.commit_all("a folder in its place");
    let marked = c.checkout().marked(Some(commit_id(&base)));
    let diff = String::from_utf8(marked.tree_diff(&base, &head)?)?;
    assert!(diff.contains("hidden words"), "[{diff}]");
    Ok(())
}
