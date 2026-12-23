//! `co check`: rustfmt, clippy and the tests over the changed crates of a small workspace, by the real cargo; what
//! failed, told once, and the last line.

use std::fs;
use std::path::Path;
use std::process::Command;

use co_cli::cmd::check::Lane;
use co_fixtures::store::git;
use tempfile::TempDir;

/// A crate's manifest, `dependencies` its last section's lines.
fn manifest(name: &str, dependencies: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n{dependencies}")
}

/// A library that is formatted, that clippy passes, and whose one test passes.
const SOUND: &str = "\
//! A library.

/// Its number.
pub fn one() -> u32 {
    1
}

#[cfg(test)]
mod tests {
    #[test]
    fn one_is_one() {
        assert_eq!(super::one(), 1);
    }
}
";

/// `SOUND` with `body` as its test's.
fn testing(body: &str) -> String {
    SOUND.replace("assert_eq!(super::one(), 1);", body)
}

/// A checkout whose workspace holds `base`, `top`, which depends on it, and `co-cli`, which depends on neither, all
/// sound and committed as `origin/main`.
struct Checkout {
    folder: TempDir,
    /// Where the workspace lies, from the root.
    workspace: &'static str,
}

/// A check that ended: its code, standard output and standard error.
struct Ran {
    code: Option<i32>,
    out: String,
    err: String,
}

impl Ran {
    /// The last line of its output.
    fn last(&self) -> &str {
        self.out.lines().last().unwrap_or_default()
    }

    /// How many times its output holds `text`.
    fn holds(&self, text: &str) -> usize {
        self.out.matches(text).count()
    }
}

impl Checkout {
    fn open() -> Checkout {
        Checkout::with("build/rust")
    }

    /// A checkout whose workspace lies in the folder `workspace`, from its root.
    fn with(workspace: &'static str) -> Checkout {
        let checkout = Checkout {
            folder: tempfile::tempdir().expect("a folder"),
            workspace,
        };
        checkout.held(
            "Cargo.toml",
            "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n",
        );
        for (name, dependencies) in [("base", ""), ("top", "base = { path = \"../base\" }\n"), ("co-cli", "")] {
            checkout.held(&format!("crates/{name}/Cargo.toml"), &manifest(name, dependencies));
            checkout.library(name, SOUND);
        }
        checkout.write("README.md", "A company.\n");
        checkout.write(".gitignore", "target\n");
        let root = checkout.root();
        let locked = Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(root.join(workspace))
            .output()
            .expect("cargo runs");
        assert!(locked.status.success(), "{}", String::from_utf8_lossy(&locked.stderr));
        git(root, &["init", "-q", "-b", "main"]);
        checkout.commit();
        git(root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        checkout
    }

    fn root(&self) -> &Path {
        self.folder.path()
    }

    /// Writes `text` to the file at `path`, from the root.
    fn write(&self, path: &str, text: &str) {
        let path = self.root().join(path);
        fs::create_dir_all(path.parent().expect("a file in a folder")).expect("its folder");
        fs::write(path, text).expect("the file");
    }

    /// Writes `text` to the file at `path`, from the workspace.
    fn held(&self, path: &str, text: &str) {
        self.write(&Path::new(self.workspace).join(path).to_string_lossy(), text);
    }

    /// Makes `text` the library of `name`.
    fn library(&self, name: &str, text: &str) {
        self.held(&format!("crates/{name}/src/lib.rs"), text);
    }

    fn commit(&self) {
        git(self.root(), &["add", "."]);
        git(self.root(), &["commit", "-q", "-m", "a change"]);
    }

    /// `co check <args>` in the workspace's folder, as the lane runs it.
    fn check(&self, args: &[&str]) -> Ran {
        self.check_in(self.workspace, args)
    }

    fn check_in(&self, folder: &str, args: &[&str]) -> Ran {
        Ran::of(self.command(folder, args).env_remove("LANE4_WORKTREE"))
    }

    /// `co check <args>` in `folder`, as a command that holds the lane.
    fn command(&self, folder: &str, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_co"));
        command
            .arg("check")
            .args(args)
            .current_dir(self.root().join(folder))
            .env("LANE4_LOCKED", "2")
            .env("CARGO_TARGET_DIR", self.root().join(self.workspace).join("target"));
        command
    }
}

impl Ran {
    fn of(command: &mut Command) -> Ran {
        let ran = command.output().expect("co runs");
        Ran {
            code: ran.status.code(),
            out: String::from_utf8_lossy(&ran.stdout).into_owned(),
            err: String::from_utf8_lossy(&ran.stderr).into_owned(),
        }
    }
}

/// Break: print a passed step's output, and the one line becomes many.
#[test]
fn a_check_that_passes_prints_one_line_and_names_its_crates() {
    let checkout = Checkout::open();
    checkout.library("base", &SOUND.replace("A library.", "Another library."));
    checkout.write("README.md", "Another company.\n");

    let ran = checkout.check(&[]);

    assert_eq!(ran.code, Some(0), "{}{}", ran.out, ran.err);
    assert_eq!(ran.out.lines().count(), 1, "{}", ran.out);
    let told = "co check: passed: fmt ok, clippy ok, tests ok (2 passed, 0 failed, 0 ignored); crates changed since \
                origin/main and those that depend on them: base top; 1 changed files outside the workspace not checked; ";
    assert!(ran.out.starts_with(told), "{}", ran.out);
}

/// Break: stop at the first failed step, and clippy's error and the failed test go untold; print the tests' text whole,
/// and the passed test shows.
#[test]
fn each_steps_failures_are_printed_once_and_the_first_ones_code_is_the_checks() {
    let checkout = Checkout::open();
    checkout.library("base", &SOUND.replace("    1\n", "    return 1;\n"));
    checkout.library("co-cli", &SOUND.replace("    1\n", "      1\n"));
    let beside = "    #[test]\n    fn beside_it_passes() {}\n\n    #[test]\n";
    let top = testing("assert_eq!(super::one(), 2, \"one is not two\");");
    checkout.library("top", &top.replace("    #[test]\n", beside));
    checkout.write(
        "build/rust/crates/top/tests/other.rs",
        "#[test]\nfn another_passes() {}\n",
    );

    let ran = checkout.check(&["--all"]);

    assert_eq!(ran.code, Some(1), "{}", ran.out);
    assert_eq!(ran.holds("not formatted: "), 1, "{}", ran.out);
    assert_eq!(ran.holds("crates/co-cli/src/lib.rs"), 1, "{}", ran.out);
    assert_eq!(ran.holds("unneeded `return` statement"), 1, "{}", ran.out);
    assert_eq!(ran.holds("tests of `-p top --lib` failed:"), 1, "{}", ran.out);
    assert_eq!(ran.holds("one is not two"), 1, "{}", ran.out);
    assert_eq!(ran.holds("_passes"), 0, "{}", ran.out);
    let told = "co check: FAILED: fmt FAILED (1 files not formatted), clippy FAILED (1 errors), tests FAILED (4 \
                passed, 1 failed, 0 ignored); every crate; ";
    assert!(ran.last().starts_with(told), "{}", ran.out);
    let logs = checkout.root().canonicalize().expect("the root").join(".git/co-check");
    assert!(
        ran.last().ends_with(&format!("; whole output: {}", logs.display())),
        "{}",
        ran.out
    );
    let tests = fs::read_to_string(logs.join("tests.log")).expect("the tests' log");
    assert!(tests.contains("test another_passes ... ok"), "{tests}");
}

/// Break: exit 1 for any failure, and a caller cannot tell cargo's own code.
#[test]
fn failed_tests_alone_end_the_check_with_cargos_code() {
    let checkout = Checkout::open();
    checkout.library("top", &testing("panic!(\"no\");"));

    let ran = checkout.check(&[]);

    assert_eq!(ran.code, Some(101), "{}", ran.out);
    let told = "co check: FAILED: fmt ok, clippy ok, tests FAILED (0 passed, 1 failed, 0 ignored); ";
    assert!(ran.last().starts_with(told), "{}", ran.out);
}

/// Break: end a run at the first result line, and the run a failed test printed is counted as its own.
#[test]
fn a_failed_test_that_prints_another_run_is_counted_once() {
    let checkout = Checkout::open();
    let inner = "\\n\\nrunning 1 test\\ntest inner ... FAILED\\n\\nfailures:\\n\\nfailures:\\n    inner\\n\\ntest \
                 result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\\n\\nafter it";
    checkout.library(
        "top",
        &testing(&format!("panic!(\n            \"{inner}\"\n        );")),
    );

    let ran = checkout.check(&["top"]);

    assert_eq!(ran.holds("after it"), 1, "{}", ran.out);
    let told = "tests FAILED (0 passed, 1 failed, 0 ignored); crates top; ";
    assert!(ran.last().contains(told), "{}", ran.out);
}

/// Break: read only the result lines, and a test program that ended without one is no failure of its own.
#[test]
fn a_test_program_that_dies_is_told_with_its_signal() {
    let checkout = Checkout::open();
    checkout.library("top", &testing("std::process::abort();"));

    let ran = checkout.check(&["top"]);

    assert_eq!(ran.code, Some(128 + 6), "{}", ran.out);
    assert_eq!(ran.holds("tests of `-p top --lib` died by signal 6:"), 1, "{}", ran.out);
    assert!(
        ran.last()
            .contains("0 passed, 0 failed, 0 ignored, 1 test programs died"),
        "{}",
        ran.out
    );
}

/// Break: tell each step's texts whatever an earlier one told, and the compiler's error shows twice.
#[test]
fn an_error_that_stops_the_build_is_told_once() {
    let checkout = Checkout::open();
    checkout.library("top", &SOUND.replace("    1\n", "    one\n"));

    let ran = checkout.check(&["top"]);

    assert_eq!(ran.code, Some(101), "{}", ran.out);
    assert_eq!(ran.holds("error[E0308]"), 1, "{}", ran.out);
    assert!(ran.last().contains("tests FAILED (they did not build)"), "{}", ran.out);
}

/// Break: print nothing for a failure no text was read from, and a build script's is told by no words.
#[test]
fn a_failure_of_cargos_own_is_told_in_its_words() {
    let checkout = Checkout::open();
    checkout.write(
        "build/rust/crates/top/build.rs",
        "fn main() {\n    panic!(\"no generator\");\n}\n",
    );

    let ran = checkout.check(&["top"]);

    assert_eq!(ran.code, Some(101), "{}", ran.out);
    assert!(ran.holds("failed to run custom build command") > 0, "{}", ran.out);
    assert!(ran.holds("no generator") > 0, "{}", ran.out);
    assert!(
        ran.last().contains("clippy FAILED (cargo's own words above)"),
        "{}",
        ran.out
    );
}

/// Break: pass when nothing changed, and a check that ran nothing reads as one that passed.
#[test]
fn a_check_of_nothing_is_refused() {
    let checkout = Checkout::open();
    checkout.write("README.md", "Another company.\n");

    let ran = checkout.check(&[]);

    assert_ne!(ran.code, Some(0));
    let told = "co check: no crate changed since origin/main, nothing ran; 1 changed files outside the workspace \
                not checked; name crates, or --all";
    assert!(ran.err.contains(told), "{}", ran.err);
}

/// Break: read only the working tree's changes, and a committed or an untracked one is not checked.
#[test]
fn committed_and_untracked_changes_are_checked() {
    let checkout = Checkout::open();
    git(checkout.root(), &["switch", "-q", "-c", "work"]);
    checkout.library("top", &SOUND.replace("A library.", "Another library."));
    checkout.commit();
    checkout.write("build/rust/crates/co-cli/tests/new.rs", "#[test]\nfn it_is_new() {}\n");

    let ran = checkout.check_in("", &[]);

    assert!(ran.last().contains(": co-cli top; "), "{}{}", ran.out, ran.err);
}

/// A crate's tests are built by no other crate, and a file of theirs may be read by another's. Break: check each crate
/// that depends on one whose tests changed, and `top` is checked for nothing; or leave out the readers, and a changed
/// fixture breaks `co-cli` unseen.
#[test]
fn a_change_of_tests_alone_checks_their_crate_and_those_that_read_them() {
    let checkout = Checkout::open();
    checkout.held(
        "crates/co-cli/tests/reads.rs",
        "#[test]\nfn it_reads() {\n    assert_eq!(include_str!(\"../../base/tests/words.txt\"), \"new\");\n}\n",
    );
    checkout.held("crates/base/tests/words.txt", "old");
    checkout.commit();
    git(checkout.root(), &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    checkout.held("crates/base/tests/words.txt", "new");

    let ran = checkout.check(&[]);

    assert_eq!(ran.code, Some(0), "{}{}", ran.out, ran.err);
    assert!(ran.last().contains(": base co-cli; "), "{}", ran.out);
}

/// Break: skip the doc tests, and one that fails passes.
#[test]
fn a_failed_doc_test_fails_the_check() {
    let checkout = Checkout::open();
    let example = "/// Its number.\n///\n/// ```\n/// assert_eq!(top::one(), 2, \"two\");\n/// ```\n";
    checkout.library("top", &SOUND.replace("/// Its number.\n", example));

    let ran = checkout.check(&["top"]);

    assert_eq!(ran.code, Some(101), "{}", ran.out);
    assert!(ran.holds("doc tests failed:") > 0, "{}", ran.out);
    assert!(ran.holds("src/lib.rs - one (line ") > 0, "{}", ran.out);
    assert!(
        ran.last().contains("tests FAILED (1 passed, 1 failed, 0 ignored)"),
        "{}",
        ran.out
    );
}

/// Break: ask the lane's copy which crates changed, and it names none, being one commit; or build the checkout's own
/// files, and an edit during the run reaches it.
#[test]
fn a_check_in_the_lane_builds_the_copy_and_names_the_checkouts_changes() {
    let checkout = Checkout::open();
    checkout.library("top", &SOUND.replace("A library.", "Another library."));
    let copy = Checkout::open();
    copy.library("top", &testing("panic!(\"in the copy\");"));

    let ran = Ran::of(copy.command("build/rust", &[]).env("LANE4_WORKTREE", checkout.root()));

    assert_eq!(ran.holds("in the copy"), 1, "{}{}", ran.out, ran.err);
    assert!(ran.last().contains("depend on them: top; "), "{}", ran.out);
    assert!(ran.last().ends_with(".git/co-check"), "{}", ran.out);
    assert!(checkout.root().join(".git/co-check/tests.log").is_file());
}

/// Break: count a shared file as outside every crate, and a changed lint table checks nothing.
#[test]
fn a_shared_file_or_no_merge_base_checks_every_crate() {
    let checkout = Checkout::open();
    checkout.write("build/rust/clippy.toml", "too-many-lines-threshold = 90\n");
    let shared = checkout.check(&[]);
    assert!(
        shared
            .last()
            .contains("; every crate, since build/rust/clippy.toml changed; "),
        "{}{}",
        shared.out,
        shared.err
    );

    git(checkout.root(), &["update-ref", "-d", "refs/remotes/origin/main"]);
    let alone = checkout.check(&[]);
    assert!(
        alone
            .last()
            .contains("; every crate, since git names no merge base with origin/main; "),
        "{}{}",
        alone.out,
        alone.err
    );
}

#[test]
fn a_name_that_is_no_crates_is_refused() {
    let ran = Checkout::open().check(&["bottom"]);

    assert_ne!(ran.code, Some(0));
    assert!(
        ran.err.contains("no crate bottom in the workspace: base co-cli top"),
        "{}",
        ran.err
    );
}

/// Break: check any folder with a workspace at build/rust, and another repository's code runs.
#[test]
fn a_checkout_of_another_repository_is_refused() {
    let checkout = Checkout::open();
    fs::remove_dir_all(checkout.root().join("build/rust/crates/co-cli")).expect("the crate");
    let lacking = checkout.check(&["--all"]);
    fs::remove_dir_all(checkout.root().join("build")).expect("the workspace");
    let bare = checkout.check_in("", &["--all"]);

    for ran in [lacking, bare] {
        assert_ne!(ran.code, Some(0));
        assert!(ran.err.contains("holds no workspace of co"), "{}", ran.err);
        assert_eq!(ran.out, "");
    }
}

/// Break: look for the workspace in `build/rust` alone, and a clone that is the workspace is refused. Break: compare a
/// changed file with the crates' folders from the root, and the clone in the lane's folder names no crate.
#[test]
fn a_clone_whose_root_is_the_workspace_is_checked() {
    let checkout = Checkout::with("");
    checkout.library("base", &SOUND.replace("A library.", "Another library."));
    let ran = checkout.check(&[]);
    let told = "co check: passed: fmt ok, clippy ok, tests ok (2 passed, 0 failed, 0 ignored); crates changed since \
                origin/main and those that depend on them: base top; ";
    assert!(ran.out.starts_with(told), "{}{}", ran.out, ran.err);

    // The lane lays its copy of a clone's files at `build/rust`.
    let copy = Checkout::open();
    copy.library("top", &testing("panic!(\"no\");"));
    let ran = Ran::of(copy.command("build/rust", &[]).env("LANE4_WORKTREE", checkout.root()));
    assert!(
        ran.last().contains("depend on them: base top; "),
        "{}{}",
        ran.out,
        ran.err
    );
    assert_eq!(ran.holds("tests of `-p top --lib` failed:"), 1, "{}", ran.out);

    checkout.write("README.md", "Another text.\n");
    let ran = checkout.check(&[]);
    assert!(
        ran.last().contains("; every crate, since README.md changed; "),
        "{}",
        ran.out
    );
}

#[test]
fn a_main_checkout_without_the_script_has_no_lane() {
    let folder = tempfile::tempdir().expect("a folder");
    assert!(Lane::of(folder.path()).is_none());
}
