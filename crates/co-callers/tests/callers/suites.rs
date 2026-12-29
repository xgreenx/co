//! The tests that start a fence, run outside of one: which of a program's tests that are, what they find there, and what
//! comes of them. A script stands for each test program, and answers as one does.

use std::{
    error::Error,
    fs,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
};

use co_callers::{
    Outside,
    Program,
    Results,
    ScriptPrograms,
    Suite,
    SuiteError,
    Suites,
    Tested,
};
use co_core::{
    Command,
    CommandRunner,
    Done,
    RunError,
    System,
};
use serde::Deserialize;
use tempfile::TempDir;

use crate::compiled::Written as _;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// Has a shell read each program: one that was just written may still be open for writing in a child of another test, and
/// Linux starts no such file.
struct Shell;

impl CommandRunner for Shell {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let words = ["/bin/sh".to_owned()].into_iter();
        let words = words.chain(command.argv().iter().cloned());
        System::default().run(&command.clone().with_argv(words))
    }
}

/// A build's folder with a checkout, and what the programs find outside of it.
struct Place {
    folder: TempDir,
    built: PathBuf,
}

impl Place {
    /// One with a `node` and with TypeScript.
    fn new() -> Outcome<Place> {
        let folder = tempfile::tempdir()?;
        let at = folder.path().canonicalize()?;
        fs::create_dir_all(at.join("build/code"))?;
        at.put("compiler/rustc", "")?;
        for tool in ["node", "npm"] {
            at.put(&format!("nodes/bin/{tool}"), "")?;
        }
        fs::create_dir(at.join("scripts"))?;
        symlink(at.join("nodes/bin/node"), at.join("scripts/node"))?;
        Ok(Place {
            built: at.join("build"),
            folder,
        })
    }

    /// What comes of a program that has the tests `tests` and does `does` with the names in `"$@"`.
    fn run(&self, tests: &[&str], does: &str) -> Outcome<Result<Results, SuiteError>> {
        self.run_text(&Place::text(tests, does), |_| Ok(()))
    }

    /// The same where all of its tests run.
    fn run_whole(
        &self,
        tests: &[&str],
        does: &str,
    ) -> Outcome<Result<Results, SuiteError>> {
        self.run_of(Tested::All, &Place::text(tests, does), |_| Ok(()))
    }

    /// The program that has the tests `tests` and does `does` with the names in `"$@"`.
    fn text(tests: &[&str], does: &str) -> String {
        let tests: String = tests.iter().map(|test| format!("{test}: test\n")).collect();
        format!(
            "case $1 in --list) cat <<'END'\n{tests}\n{} tests, 0 benchmarks\nEND\nexit;; esac\nshift\n{does}\n",
            tests.lines().count()
        )
    }

    /// What comes of the program `text`, once `change` was done to its file.
    fn run_text(
        &self,
        text: &str,
        change: impl FnOnce(&Path) -> Outcome,
    ) -> Outcome<Result<Results, SuiteError>> {
        self.run_of(Tested::Fenced, text, change)
    }

    /// The same of `tested`.
    fn run_of(
        &self,
        tested: Tested,
        text: &str,
        change: impl FnOnce(&Path) -> Outcome,
    ) -> Outcome<Result<Results, SuiteError>> {
        let path = self.built.join("target/debug/deps/all-1");
        let suite = Suite {
            package: "shop".to_owned(),
            test: "all".to_owned(),
        };
        let suites = Suites {
            tested,
            starts: vec![(suite, path.clone())],
            programs: vec![Program {
                path: path.clone(),
                bytes: text.into(),
            }],
        };
        let laid = suites.laid(self.built.clone())?;
        change(&path)?;
        let at = self.folder.path().canonicalize()?;
        Ok(laid.run(Outside {
            compiler: &at.join("compiler"),
            scripts: &at.join("scripts"),
            runner: &Shell,
        }))
    }
}

/// The end of a program all of whose tests pass.
const PASSES: &str = "printf '\\ntest result: ok. %s passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.1s\\n' $#";
/// That of one whose test `$1` fails.
const FAILS: &str = "printf '\\nfailures:\\n\\n---- %s stdout ----\\nno\\n\\nfailures:\\n    %s\\n\\ntest result: FAILED. %s passed; 1 failed; 0 ignored\\n' $1 $1 $(($# - 1)); exit 101";

/// Breaks: start every test; take a part of a word for the module; or take the name of a test for it.
#[test]
fn only_tests_in_a_module_sandbox_start() -> Outcome {
    let tests = [
        "plain::adds",
        "plain::sandbox",
        "sandboxed::adds",
        "my_sandbox::adds",
        "laid::sandbox::closes",
        "sandbox::fence::closes",
    ];
    let does = format!("echo \"started $*\"\n{PASSES}");
    let results = Place::new()?.run(&tests, &does)??;
    assert!(
        results
            .said
            .contains("started laid::sandbox::closes sandbox::fence::closes\n"),
        "{}",
        results.said
    );
    assert!(
        results.red.is_empty() && results.left.is_empty(),
        "{results:?}"
    );
    Ok(())
}

/// Breaks: take a module of a program, or a file beside the tests, for a program of its own; or leave out one that is a file.
#[test]
fn a_test_program_is_told_by_the_place_of_its_file() {
    let of = |file: &str, tested| Suite::of(file, tested).map(|suite| suite.to_string());
    for (file, fenced, whole) in [
        ("crates/shop/tests/all/main.rs", None, Some("shop all")),
        ("crates/shop/tests/lamps.rs", None, Some("shop lamps")),
        ("crates/shop/tests/all/bills.rs", None, None),
        ("crates/shop/tests/all/bills/main.rs", None, None),
        ("crates/shop/tests/all/sandbox.rs", Some("shop all"), None),
        (
            "crates/shop/tests/all/sandbox/fence.rs",
            Some("shop all"),
            None,
        ),
        ("crates/shop/src/main.rs", None, None),
        ("tests/all/main.rs", None, None),
    ] {
        assert_eq!(of(file, Tested::Fenced).as_deref(), fenced, "{file}");
        assert_eq!(of(file, Tested::All).as_deref(), whole, "{file}");
    }
}

/// Breaks: leave out a test in no module `sandbox`; or start as many at a time as the machine has processors.
#[test]
fn of_the_whole_suite_each_test_starts_a_few_at_a_time() -> Outcome {
    let tests = ["adds", "plain::adds", "sandbox::fence::closes"];
    let does = format!("echo \"started $* by $RUST_TEST_THREADS\"\n{PASSES}");
    let said = Place::new()?.run_whole(&tests, &does)??.said;
    let started = "started adds plain::adds sandbox::fence::closes by 3\n";
    assert!(said.contains(started), "{said}");
    Ok(())
}

/// Breaks: hand on our environment; give the home of this user; or put the folder of `node` itself on the path, where `npm`
/// lies beside it.
#[test]
fn a_test_finds_what_it_is_given_and_nothing_of_ours() -> Outcome {
    let does = format!(
        "/usr/bin/env\necho \"home $(ls -A \"$HOME\" | wc -l | tr -d ' ')\"\n\
         echo \"programs $(ls \"$(echo \"$PATH\" | cut -d: -f2)\")\"\n{PASSES}"
    );
    let place = Place::new()?;
    let said = place.run(&["sandbox::a"], &does)??.said;
    let ours = ["HOME", "TMPDIR", "PATH", "LANG", "CO_TYPESCRIPT"];
    // The shell sets the others itself.
    let shell = ["PWD", "OLDPWD", "SHLVL", "_"];
    let names = said
        .lines()
        .take_while(|line| !line.starts_with("home "))
        .filter_map(|line| line.split_once('=').map(|(name, _)| name));
    let other: Vec<&str> = names
        .filter(|name| !ours.contains(name) && !shell.contains(name))
        .collect();
    assert_eq!(other, [""; 0], "{said}");
    assert!(said.contains("home 0\n"), "{said}");
    assert!(said.contains("programs node\n"), "{said}");
    Ok(())
}

/// Break: count a test that starts `node` as red, or as passed, where there is none.
#[test]
fn without_node_the_tests_that_start_it_are_named_as_not_run() -> Outcome {
    let place = Place::new()?;
    fs::remove_file(place.folder.path().join("scripts/node"))?;
    let tests = ["sandbox::fence::a", "sandbox::node::b"];
    let does = format!("echo \"started $*\"\n{PASSES}");
    let results = place.run(&tests, &does)??;
    assert!(
        results.said.contains("started sandbox::fence::a\n"),
        "{results:?}"
    );
    let left: Vec<&String> = results.left.iter().collect();
    assert_eq!(left, ["shop all sandbox::node::b"]);
    assert!(results.red.is_empty(), "{results:?}");
    Ok(())
}

/// Breaks: tell a test that is red once; or run all of them again.
#[test]
fn a_test_is_red_that_fails_again_alone() -> Outcome {
    let place = Place::new()?;
    let tests = ["sandbox::a", "sandbox::b"];
    let red = place.run(&tests, FAILS)??.red;
    let red: Vec<&String> = red.iter().collect();
    assert_eq!(red, ["shop all sandbox::a"]);

    let place = Place::new()?;
    let once =
        format!("if [ $# = 1 ]; then echo \"alone $1\"; {PASSES}; exit; fi\n{FAILS}");
    let results = place.run(&tests, &once)??;
    assert!(results.said.contains("alone sandbox::a\n"), "{results:?}");
    assert!(results.red.is_empty(), "{results:?}");
    Ok(())
}

/// What a real test program says of three tests, one of them ignored, with all others passed and with one failed.
const IGNORES: [&str; 2] = [
    r"
running 3 tests
test sandbox::c ... ignored, takes minutes
test sandbox::a ... ok
test sandbox::b ... ok

test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 4 filtered out; finished in 0.00s
",
    r"
running 3 tests
test sandbox::c ... ignored, takes minutes
test sandbox::b ... ok
test sandbox::a ... FAILED

failures:

---- sandbox::a stdout ----
Error: no


failures:
    sandbox::a

test result: FAILED. 1 passed; 1 failed; 1 ignored; 0 measured; 4 filtered out; finished in 0.00s
",
];

/// Breaks: wait for a result of a test that is marked `ignore`; tell nothing of one that failed beside it; or take a program
/// for passed that ran none.
#[test]
fn an_ignored_test_is_not_waited_for() -> Outcome {
    let tests = ["sandbox::a", "sandbox::b", "sandbox::c"];
    let [passes, fails] = IGNORES.map(|said| format!("cat <<'END'\n{said}END\n"));
    let results = Place::new()?.run(&tests, &passes)??;
    assert!(
        results.red.is_empty() && results.left.is_empty(),
        "{results:?}"
    );

    let does = format!("if [ $# = 1 ]; then {FAILS}; fi\n{fails}exit 101");
    let results = Place::new()?.run(&tests, &does)??;
    let red: Vec<&String> = results.red.iter().collect();
    assert_eq!(red, ["shop all sandbox::a"]);
    assert!(results.left.is_empty(), "{results:?}");

    let none = "printf '\\ntest result: ok. 0 passed; 0 failed; 3 ignored\\n'";
    let none = Place::new()?.run(&tests, none)?;
    assert!(
        matches!(none, Err(SuiteError::Unfinished { .. })),
        "{none:?}"
    );
    Ok(())
}

/// Breaks: take a program without such a test for one that passed; or one that ended midway, or that ran fewer tests.
#[test]
fn a_program_without_a_result_of_each_test_tells_nothing() -> Outcome {
    let none = Place::new()?.run(&["plain::adds"], PASSES)?;
    assert!(matches!(none, Err(SuiteError::NoTests(_))), "{none:?}");
    let ends = [
        "echo 'test sandbox::a ... ok'; kill -9 $$",
        "exit 0",
        "set -- one; printf '\\ntest result: ok. 1 passed; 0 failed; 0 ignored\\n'",
        "printf '\\ntest result: ok. 2 passed; 0 failed; 0 ignored\\n'; exit 101",
    ];
    for does in ends {
        let ended = Place::new()?.run(&["sandbox::a", "sandbox::b"], does)?;
        assert!(
            matches!(ended, Err(SuiteError::Unfinished { .. })),
            "{does}: {ended:?}"
        );
    }
    Ok(())
}

/// Break: hash the programs once they have run.
#[test]
fn a_program_that_changed_since_its_build_does_not_start() -> Outcome {
    let place = Place::new()?;
    let marks = place.folder.path().join("started");
    let text = format!("echo started > {}\n", marks.display());
    let refused = place.run_text(&text, |program| {
        fs::remove_file(program)?;
        Ok(fs::write(program, format!("{text}\n"))?)
    })?;
    assert!(
        matches!(refused, Err(SuiteError::Changed(_))),
        "{refused:?}"
    );
    assert!(!marks.exists());
    Ok(())
}

/// The lock file of our script.
#[derive(Deserialize)]
struct Locked {
    packages: Packages,
}

#[derive(Deserialize)]
struct Packages {
    #[serde(rename = "node_modules/typescript")]
    typescript: Package,
}

#[derive(Deserialize)]
struct Package {
    version: String,
}

/// Break: have the script ask for another version than the lock file names.
#[test]
fn the_script_asks_for_the_typescript_that_its_lock_file_names() -> Outcome {
    let locked: Locked =
        serde_json::from_str(include_str!("../../script/package-lock.json"))?;
    assert_eq!(locked.packages.typescript.version, ScriptPrograms::VERSION);
    Ok(())
}
