//! The tests for macOS alone, run outside of a fence: which of a program's tests that are, what they find there, and what
//! comes of them. A script stands for each test program, and answers as one does.

use std::{
    error::Error,
    fs,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    time::Duration,
};

use co_callers::{
    Outside,
    Program,
    Results,
    ScriptPrograms,
    Suite,
    SuiteError,
    Suites,
};
use co_sys::Process;
use serde::Deserialize;
use tempfile::TempDir;

use crate::compiled::Written as _;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// A build's folder with a checkout, and what the programs find outside of it.
struct Place {
    folder: TempDir,
    built: PathBuf,
    /// How long the tests may take.
    time: Duration,
    /// The names of the test programs.
    tests: &'static [&'static str],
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
            time: Duration::from_secs(60),
            tests: &["all"],
        })
    }

    /// What comes of a program that has the tests `tests` and does `does` with the names in `"$@"`.
    fn run(&self, tests: &[&str], does: &str) -> Outcome<Result<Results, SuiteError>> {
        let tests: String = tests.iter().map(|test| format!("{test}: test\n")).collect();
        let text = format!(
            "case $1 in --list) cat <<'END'\n{tests}\n{} tests, 0 benchmarks\nEND\nexit;; esac\nshift\n{does}\n",
            tests.lines().count()
        );
        self.run_text(&text, |_| Ok(()))
    }

    /// What comes of the program `text`, once `change` was done to its file.
    fn run_text(
        &self,
        text: &str,
        change: impl FnOnce(&Path) -> Outcome,
    ) -> Outcome<Result<Results, SuiteError>> {
        let path = self.built.join("target/debug/deps/all-1");
        let suite = |test: &str| Suite {
            package: "shop".to_owned(),
            test: test.to_owned(),
        };
        let suites = Suites {
            starts: self
                .tests
                .iter()
                .map(|test| (suite(test), path.clone()))
                .collect(),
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
            // A shell reads each program: one that was just written may still be open for writing in a child of another test,
            // and Linux starts no such file.
            starts: &|program| {
                let mut shell = Command::new("/bin/sh");
                shell.arg(program);
                shell
            },
            time: self.time,
        }))
    }

    /// Lines of a program that leave a process behind in a group of its own, and write its pid down.
    fn leaves(&self) -> String {
        let pid = self.left().display().to_string();
        format!("/bin/bash -c 'set -m; sleep 300 & echo $! > \"{pid}\"'")
    }

    fn left(&self) -> PathBuf {
        self.built.join("left")
    }

    /// Whether the process that [`Place::leaves`] started still runs.
    fn left_runs(&self) -> Outcome<bool> {
        let pid = fs::read_to_string(self.left())?.trim().parse()?;
        Ok(Process(pid).entry().is_some_and(|entry| !entry.exited))
    }
}

/// The end of a program all of whose tests pass.
const PASSES: &str = "printf '\\ntest result: ok. %s passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.1s\\n' $#";
/// That of one whose test `$1` fails.
const FAILS: &str = "printf '\\nfailures:\\n\\n---- %s stdout ----\\nno\\n\\nfailures:\\n    %s\\n\\ntest result: FAILED. %s passed; 1 failed; 0 ignored\\n' $1 $1 $(($# - 1)); exit 101";

/// The programs that are built, by the files of a commit. Breaks: leave out a program with one of the two modules alone; or build
/// one for a file whose name holds the word.
#[test]
fn a_program_is_built_for_a_file_of_a_module_sandbox_or_macos() {
    let of = |file: &str| Suite::of(file).map(|suite| suite.to_string());
    for file in [
        "crates/shop/tests/all/sandbox.rs",
        "crates/shop/tests/all/run/macos.rs",
        "crates/shop/tests/all/macos/thread.rs",
    ] {
        assert_eq!(of(file).as_deref(), Some("shop all"), "{file}");
    }
    for file in [
        "crates/shop/tests/all/main.rs",
        "crates/shop/tests/all/macosx.rs",
        "crates/shop/src/macos.rs",
        "crates/shop/tests/all/macos.toml",
    ] {
        assert_eq!(of(file), None, "{file}");
    }
}

/// Breaks: start every test; leave out those of either module; take a part of a word for one; or take the name of a test for
/// it.
#[test]
fn only_tests_in_a_module_sandbox_or_macos_start() -> Outcome {
    let tests = [
        "plain::adds",
        "plain::sandbox",
        "plain::macos",
        "sandboxed::adds",
        "my_sandbox::adds",
        "laid::sandbox::closes",
        "sandbox::fence::closes",
        "run::macos::lists",
    ];
    let does = format!("echo \"started $*\"\n{PASSES}");
    let results = Place::new()?.run(&tests, &does)??;
    assert!(
        results.said.contains(
            "started laid::sandbox::closes sandbox::fence::closes run::macos::lists\n"
        ),
        "{}",
        results.said
    );
    assert!(
        results.red.is_empty() && results.left.is_empty(),
        "{results:?}"
    );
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

/// Breaks: wait for a test without end; tell one that waits as passed, or one that failed before as waiting; leave out what
/// did not begin; or let go on what the program started in a group of its own.
#[test]
fn tests_past_their_time_are_ended_and_named() -> Outcome {
    let place = Place {
        time: Duration::from_secs(3),
        tests: &["all", "more"],
        ..Place::new()?
    };
    let tests = ["sandbox::a", "sandbox::b", "sandbox::c", "sandbox::d"];
    let does = format!(
        "{}\necho 'test sandbox::a ... ok'\necho 'test sandbox::b ... FAILED'\n\
         echo 'test sandbox::c - should panic ... ok'\n\
         echo 'test sandbox::d has been running for over 60 seconds'\nsleep 300",
        place.leaves()
    );
    let results = place.run(&tests, &does)??;
    let red: Vec<&String> = results.red.iter().collect();
    assert_eq!(red, ["shop all sandbox::b"], "{results:?}");
    let late: Vec<&String> = results.late.iter().collect();
    assert_eq!(late, ["shop all sandbox::d", "shop more"], "{results:?}");
    assert!(!place.left_runs()?);
    Ok(())
}

/// Break: end the group of a test program alone.
#[test]
fn what_a_program_left_in_another_group_ends_with_it() -> Outcome {
    let place = Place::new()?;
    let results =
        place.run(&["sandbox::a"], &format!("{}\n{PASSES}", place.leaves()))??;
    assert!(
        results.red.is_empty() && results.late.is_empty(),
        "{results:?}"
    );
    assert!(!place.left_runs()?);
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
