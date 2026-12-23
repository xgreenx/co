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

/// A word of the sample's `company.words`, in two parts so that this file holds none.
const NAME: &str = concat!("Love", "lace");

/// Break: search the whole file, and the name that stood there before is told too; or leave out a new file, and its
/// name passes; or take any folder called `tests` for a crate's own, and the id under `src/tests` passes.
#[test]
fn a_change_that_names_the_company_is_refused_before_any_step() {
    let checkout = Checkout::open();
    checkout.library("top", &SOUND.replace("A library.", &format!("The library of {NAME}.")));
    checkout.commit();
    git(checkout.root(), &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    checkout.library(
        "top",
        &SOUND.replace("A library.", &format!("The library of {NAME}.\n//!\n//! It counts.")),
    );
    let before = checkout.check(&[]);
    assert_eq!(before.code, Some(0), "{}{}", before.out, before.err);

    checkout.library("base", &SOUND.replace("Its number.", &format!("The number of {NAME}.")));
    checkout.held("crates/base/src/new.rs", "//! As decided in P-0042.\n");
    checkout.held("crates/base/src/tests/data.rs", "//! As decided in P-0042.\n");
    checkout.held("crates/base/tests/data.rs", "//! As decided in P-0042.\n");
    checkout.write("README.md", &format!("The company of {NAME}.\n"));
    let ran = checkout.check(&[]);

    assert_ne!(ran.code, Some(0));
    assert_eq!(ran.out, "");
    let told = format!(
        "nothing ran:\n  build/rust/crates/base/src/lib.rs:3: {NAME}\n  build/rust/crates/base/src/new.rs:1: P-0042\n  \
         build/rust/crates/base/src/tests/data.rs:1: P-0042\n\
         A name belongs"
    );
    assert!(ran.err.contains(&told), "{}", ran.err);
}

/// Break: read the paths of files with added lines alone, and an empty file's name passes. Break: read a folder as a
/// file; a clone inside the checkout ends the check.
#[test]
fn a_new_file_without_lines_is_searched_and_another_repository_is_not() {
    let checkout = Checkout::open();
    let inner = checkout.root().join("build/rust/crates/base/inner");
    fs::create_dir_all(&inner).expect("a folder");
    git(&inner, &["init", "-q"]);
    checkout.held("crates/base/inner/a.txt", NAME);
    checkout.library("base", &SOUND.replace("A library.", "Another library."));
    let beside = checkout.check(&["base"]);
    assert_eq!(beside.code, Some(0), "{}{}", beside.out, beside.err);

    let path = format!("crates/base/{NAME}.txt");
    checkout.held(&path, "");
    git(checkout.root(), &["add", &format!("build/rust/{path}")]);
    let ran = checkout.check(&["base"]);

    assert_ne!(ran.code, Some(0));
    let told = format!("nothing ran:\n  build/rust/{path}: {NAME}\nA name belongs");
    assert!(ran.err.contains(&told), "{}", ran.err);
}

/// Break: search only a change git can tell, and a clone without origin/main passes with a name in it.
#[test]
fn without_a_merge_base_every_file_is_searched_for_names() {
    let checkout = Checkout::open();
    checkout.library("base", &SOUND.replace("Its number.", &format!("The number of {NAME}.")));
    checkout.commit();
    git(checkout.root(), &["update-ref", "-d", "refs/remotes/origin/main"]);

    let ran = checkout.check(&[]);

    assert_ne!(ran.code, Some(0));
    assert!(ran.err.contains(&format!("lib.rs:3: {NAME}\n")), "{}", ran.err);
}

mod names {
    use std::path::Path;

    use co_cli::cmd::check::Part;
    use co_cli::cmd::check::names::Names;
    use co_cli::cmd::check::rules::Added;

    /// What a new file at `path` with `text` names, for a company of the words `ada` and `acme(?:-labs)?`.
    fn told(path: &str, text: &str) -> Vec<String> {
        told_in(Part::Code, path, text)
    }

    fn told_in(part: Part, path: &str, text: &str) -> Vec<String> {
        let names = Names::of("ada\nacme(?:-labs)?\n", "ada/co").expect("the words");
        let found = names.read(Path::new(path), part, text, &Added::Every);
        found.iter().map(ToString::to_string).collect()
    }

    /// Break: search without the words' ends, and `adapter` is a name.
    #[test]
    fn a_name_is_a_whole_word() {
        let text = "ada, adapter, canada, ada_1\nacme-labs/site and acme\n";
        assert_eq!(
            told("src/a.rs", text),
            ["src/a.rs:1: ada", "src/a.rs:2: acme-labs", "src/a.rs:2: acme"]
        );
    }

    /// Break: read a line only as it stands, and the `n` of a line's end hides the word after it.
    #[test]
    fn a_name_after_an_escape_is_found() {
        assert_eq!(told("a.rs", r#""one\nada\u0020acme""#), ["a.rs:1: ada", "a.rs:1: acme"]);
    }

    /// Break: pass each repository of the owner's.
    #[test]
    fn the_programs_own_repository_may_be_named() {
        assert_eq!(
            told("README.md", "https://github.com/ada/co and Ada/co.git\n"),
            Vec::<String>::new()
        );
        assert_eq!(told("README.md", "ada/co-private, ada/company\n"), ["README.md:1: ada"]);
    }

    /// Break: count an example's id, or a test's.
    #[test]
    fn an_id_of_a_record_is_found_outside_the_tests() {
        let text = "P-0001 T-0010 M-231000 P-42 X-1234\n";
        assert_eq!(told("src/a.rs", text), ["src/a.rs:1: T-0010", "src/a.rs:1: M-231000"]);
        assert_eq!(
            told_in(Part::Tests, "crates/a/tests/a.rs", "T-0010 ada\n"),
            ["crates/a/tests/a.rs:1: ada"]
        );
    }

    #[test]
    fn a_files_path_may_hold_no_name() {
        assert_eq!(told("src/ada.rs", ""), ["src/ada.rs: ada"]);
    }

    /// Break: take a blank line for a pattern, and it matches every line; take none, and nothing is refused.
    #[test]
    fn a_word_file_that_searches_for_nothing_is_refused() {
        for words in ["", "ada\n\n", "ada\n(\n"] {
            assert!(Names::of(words, "ada/co").is_err(), "{words:?}");
        }
    }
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

/// Break: tell a hit on any line, and the committed one shows; fail the check for a hint, and its code is 1.
#[test]
fn a_rules_hits_are_told_on_the_added_lines_alone_and_fail_nothing() {
    let checkout = Checkout::open();
    let part = |name: &str| {
        format!(
            "\nmod {name} {{\n    pub(super) fn two() -> u32 {{\n        2\n    }}\n}}\n\n/// Two.\npub fn {name}() -> u32 {{\n    {name}::two()\n}}\n"
        )
    };
    let old = format!("{SOUND}{}", part("old"));
    checkout.library("base", &old);
    checkout.commit();
    git(checkout.root(), &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    checkout.library("base", &format!("{old}{}", part("new")));
    checkout.write("build/rust/crates/top/tests/other.rs", "fn one_of(text: &str) -> &str {\n    text\n}\n\n#[test]\nfn one() {\n    assert_eq!(one_of(\"1\"), \"1\");\n}\n");

    let ran = checkout.check(&[]);

    assert_eq!(ran.code, Some(0), "{}{}", ran.out, ran.err);
    let hints: Vec<&str> = ran.out.lines().filter(|line| line.starts_with("hint: ")).collect();
    assert_eq!(
        hints,
        [
            "hint: build/rust/crates/base/src/lib.rs:28: visible to a part of the crate: `pub` or `pub(crate)`",
            "hint: build/rust/crates/top/tests/other.rs:1: fn one_of converts: a method, or `From`",
        ],
        "{}",
        ran.out
    );
    assert!(ran.last().ends_with("; 2 hints above"), "{}", ran.out);

    let ran = checkout.check(&["co-cli"]);

    assert_eq!(ran.holds("hint"), 0, "{}", ran.out);
}

/// The rules over one new file, in a workspace whose one crate is `co-core`.
mod rules {
    use co_cli::cmd::check::Part;
    use co_cli::cmd::check::rules::{Added, Rules};

    use super::*;

    const SOURCE: &str = "crates/base/src/lib.rs";
    const TEST: &str = "crates/base/tests/base.rs";

    /// Each hint on the file at `path` as `<line>: <its first words>`, up to the colon.
    fn told(path: &str, text: &str) -> Vec<String> {
        let part = if path == TEST { Part::Tests } else { Part::Code };
        let hints = Rules::of(["co-core"]).read(Path::new(path), part, text, &Added::Every);
        let hints = hints.iter().map(ToString::to_string);
        hints
            .map(|hint| hint.trim_start_matches(path).trim_start_matches(':').to_owned())
            .collect()
    }

    /// Break: take any macro of that name, and `tracing::warn!` shows too.
    #[test]
    fn a_log_names_tracing() {
        let text = "use tracing::Level;\nfn a() {\n    warn!(\"a\");\n    tracing::warn!(\"b\");\n}\n";
        assert_eq!(told(SOURCE, text), ["3: warn! logs without its path: `tracing::warn!`"]);
    }

    /// Break: read a path in a crate's own code, or leave a macro's words unread.
    #[test]
    fn a_test_reads_no_file_outside_its_crate() {
        let text = "fn a() {\n    b(\"../../../bin/co\");\n    assert_eq!(include_str!(\"../../../README.md\"), \"\");\n    b(\"../src\");\n}\n";
        let words = "a test reads a file of the repository: a fixture, or a generator's `--check`";
        assert_eq!(told(TEST, text), [format!("2: {words}"), format!("3: {words}")]);
        assert_eq!(told(SOURCE, text), Vec::<String>::new());
    }

    /// Break: read a crate's own code, whose fixture prepares the repository, or take git's name for its command.
    #[test]
    fn a_test_makes_no_repository() {
        let text = "fn a() {\n    git(&[\"init\", \"-q\"]);\n    run([\"git\", \"clone\", \"a\"]);\n    git(&[\"add\", \"init\"]);\n}\n";
        assert_eq!(
            told(TEST, text),
            [
                "2: a test runs `git init`: a copy of a prepared repository",
                "3: a test runs `git clone`: a copy of a prepared repository",
            ]
        );
        assert_eq!(told(SOURCE, text), Vec::<String>::new());
    }

    /// Break: take a constant for a type, or read an attribute's words.
    #[test]
    fn a_type_is_imported() {
        let text = "\
use std::sync::Arc;

#[serde(with = \"a::b::C\")]
#[a::b::C]
struct A(std::sync::Mutex<Arc<u8>>, std::fs::File);

fn b() -> f64 {
    tracing::field::Empty;
    std::env::var(\"a::b::C\");
    std::f64::consts::PI
}
";
        assert_eq!(
            told(SOURCE, text),
            [
                "5: `std::fs::File` by its whole path: import `File`",
                "5: `std::sync::Mutex` by its whole path: import `Mutex`",
            ]
        );
    }

    /// Break: read a trait's methods, whose names it fixes, or a test's name.
    #[test]
    fn a_text_is_read_by_from_str() {
        let text = "\
struct A;

impl A {
    fn parse(text: &str) -> Option<A> {
        None
    }
}

impl B for A {
    fn parse(text: &str) -> Option<A> {
        None
    }
}

fn number_of(text: &str) -> u8 {
    0
}

#[test]
fn the_number_of() {}
";
        assert_eq!(
            told(SOURCE, text),
            [
                "4: fn parse reads a text: the type's `FromStr`",
                "15: fn number_of converts: a method, or `From`",
            ]
        );
    }

    /// Break: take any borrowed type, or only those the file declares.
    #[test]
    fn a_function_of_an_own_type_is_its_method() {
        let text = "\
use std::path::{Path, PathBuf};
use co_core::{Command, env::Env as Variables};

enum A {}

fn a(a: &mut A) {}
fn b(command: &Command) {}
fn c(env: &Variables, n: u8) {}
fn d(path: &Path) {}
fn e(command: Command) {}
";
        assert_eq!(
            told(SOURCE, text),
            [
                "6: fn a takes a `&A` first: a method of `A`",
                "7: fn b takes a `&Command` first: a method of `Command`",
                "8: fn c takes a `&Variables` first: a method of `Variables`",
            ]
        );
    }

    /// Break: count a method's `self`, or what a framework takes apart; share by name without the type.
    #[test]
    fn parameters_that_go_together_make_a_struct() {
        let text = "\
impl A {
    fn four(&self, a: u8, b: u8, c: u8, d: u8) {}
    fn five(&self, a: u8, b: u8, c: u8, d: u8, e: u8) {}
}

fn handler(State(a): State<A>, b: u8, c: u8, d: u8, e: u8) {}

fn first(root: &Path, at: Vec<u8>) {}
fn second(
    at:   Vec<u8>,
    root: &Path,
) {}
fn third(root: &Path, at: u8) {}
";
        assert_eq!(
            told(SOURCE, text),
            [
                "3: fn five takes 5 parameters: those that go together make a struct",
                "8: fn first shares `at: Vec<u8>, root: &Path` with fn second: a struct, and both its methods",
                "9: fn second shares `at: Vec<u8>, root: &Path` with fn first: a struct, and both its methods",
            ]
        );
    }

    #[test]
    fn a_file_that_is_no_rust_says_where_it_breaks() {
        assert_eq!(
            told(SOURCE, "fn a() {}\nfn 1() {}\n"),
            ["2: no rule read this file: expected identifier"]
        );
    }

    /// Break: read a hunk's lines as its header, or a count that is left out as none.
    #[test]
    fn a_diff_names_the_lines_it_adds() {
        let diff = "--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +0,0 @@\n-a\n-b\n@@ -4 +2 @@ fn a() {\n-c\n+@@ -1 +9 @@\n@@ -9,0 +8,2 @@\n+d\n+e\n";
        let added: Added = diff.parse().expect("the diff");
        let text = "pub(super) type A = u8;\n".repeat(10);
        let hints = Rules::of([]).read(Path::new(SOURCE), Part::Code, &text, &added);
        let lines: Vec<String> = hints.iter().map(ToString::to_string).collect();
        assert_eq!(lines.len(), 3, "{lines:?}");
        for (hint, line) in lines.iter().zip([2, 8, 9]) {
            assert!(hint.starts_with(&format!("{SOURCE}:{line}: ")), "{hint}");
        }

        let deleted: Added = "@@ -1,2 +0,0 @@\n-a\n-b\n".parse().expect("a deletion");
        assert!(deleted.is_empty());

        let unread = "@@ -1,2 @@\n".parse::<Added>().expect_err("no added lines");
        assert_eq!(
            unread.to_string(),
            "git's hunk header \"@@ -1,2 @@\" names no added lines"
        );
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
