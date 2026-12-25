//! The hook git runs after a merge in the main checkout: `co update` in the background, through the lane's turn where
//! it builds.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use co_command::laid::Laid;
use co_core::company::WORK;
use co_fixtures::Program as _;
use tempfile::TempDir;

use super::text;

/// Names the program of a checkout, leaving a file `named` beside the checkout; else says how it was started into the
/// fifo beside the checkout, whose reader so waits for it.
const CO: &str = r#"#!/bin/sh
if [ "$1 $2" = "update name" ]; then touch "$(dirname "$0")/../../named"; echo co-0123; exit; fi
echo "$@" "${TURN:--}" > "$(dirname "$0")/../../said"
"#;

/// The lane's turn: starts what it is given, and says whether the folder of the locks stands.
const TURN: &str = r#"import os, sys
os.environ["TURN"] = "turn" if os.path.isdir(sys.argv[1]) else "no-locks"
os.execv(sys.argv[2], sys.argv[2:])
"#;

/// A pin of `co`, and the name that [`CO`] gives its program.
const PIN: &str = "rev = \"0123456789012345678901234567890123456789\"\n";
const BINARY: &str = "co-0123";

/// A home with a main checkout whose hook is the one co lays and whose `bin/co` is [`CO`], and a branch `merged` one
/// commit ahead of `main`.
struct Fixture {
    home: TempDir,
}

impl Fixture {
    fn open() -> Fixture {
        let fixture = Fixture {
            home: tempfile::tempdir().expect("a folder"),
        };
        let main = fixture.main();
        fs::create_dir_all(main.join("bin")).expect("a folder");
        main.join("bin/co").script(CO).expect("a program");
        fs::create_dir_all(main.join("build/lane")).expect("a folder");
        fs::write(main.join("build/lane/turn.py"), TURN).expect("the turn");
        let made = Command::new("mkfifo").arg(fixture.said()).status();
        assert!(made.expect("mkfifo runs").success());
        fixture.git(&["init", "-q", "-b", "main"]);
        fs::create_dir_all(main.join("build/co")).expect("a folder");
        fs::write(main.join("build/co/Cargo.toml"), PIN).expect("the pin");
        fixture.git(&["add", "build/co"]);
        fixture.git(&["commit", "-q", "-m", "one"]);
        fs::write(main.join("build/co/Cargo.toml"), format!("{PIN}# two\n")).expect("the pin");
        fixture.git(&["commit", "-q", "-a", "-m", "two"]);
        fixture.git(&["branch", "merged"]);
        fixture.git(&["reset", "-q", "--hard", "HEAD~1"]);
        main.join(".git/hooks/post-merge")
            .script(&text(Laid::PostMerge))
            .expect("the hook");
        fixture
    }

    fn main(&self) -> PathBuf {
        self.home.path().join("main")
    }

    fn said(&self) -> PathBuf {
        self.home.path().join("said")
    }

    fn git(&self, args: &[&str]) {
        let done = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"])
            .arg(self.main())
            .args(args)
            .env("HOME", self.home.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("TURN")
            .status();
        assert!(done.expect("git runs").success(), "{args:?}");
    }

    /// What `co` says of its start after the merge of `merged`.
    fn merge(&self) -> String {
        self.git(&["merge", "-q", "--ff-only", "merged"]);
        let (sent, said) = mpsc::channel();
        let fifo = self.said();
        // The read waits for the hook's `co` to open the fifo; a hook that starts none leaves it waiting.
        thread::spawn(move || sent.send(fs::read_to_string(fifo)));
        said.recv_timeout(Duration::from_secs(60))
            .expect("co starts within a minute")
            .expect("co's line")
    }
}

/// The lane's turn starts the build, in a folder of locks that the hook makes. Break: start `bin/co` without `turn.py`,
/// or leave the `mkdir` of the locks' folder out.
#[test]
fn a_merge_that_builds_updates_co_through_the_lanes_turn() {
    let fixture = Fixture::open();
    assert!(!fixture.home.path().join(&*WORK).exists());

    assert_eq!(fixture.merge(), "update turn\n");
}

/// Only a build waits for a lane. Break: go through `turn.py` whatever stands in `bin`.
#[test]
fn a_merge_whose_program_stands_waits_for_no_lane() {
    let fixture = Fixture::open();
    fixture.main().join("bin").join(BINARY).script("").expect("a program");

    assert_eq!(fixture.merge(), "update -\n");
}

/// `co update` fetches a release and builds nothing. Break: look at the program in `bin` alone.
#[test]
fn a_merge_whose_pin_names_a_release_waits_for_no_lane() {
    let fixture = Fixture::open();
    fixture.git(&["checkout", "-q", "merged"]);
    let pin = format!("{PIN}[package.metadata.co]\nversion = \"0.3.0\"\n");
    fs::write(fixture.main().join("build/co/Cargo.toml"), pin).expect("the pin");
    fixture.git(&["commit", "-q", "-a", "-m", "three"]);
    fixture.git(&["checkout", "-q", "main"]);

    assert_eq!(fixture.merge(), "update -\n");
}

/// A company without `build/co` has no pin to update to. Break: leave out the end where `build/co/Cargo.toml` is not
/// there, and the hook asks `co` for its program's name.
#[test]
fn a_merge_in_a_company_without_build_co_starts_nothing() {
    let fixture = Fixture::open();
    fixture.git(&["checkout", "-q", "merged"]);
    fixture.git(&["rm", "-q", "-r", "build/co"]);
    fixture.git(&["commit", "-q", "-m", "three"]);
    fixture.git(&["checkout", "-q", "main"]);

    fixture.git(&["merge", "-q", "--ff-only", "merged"]);

    assert!(!fixture.home.path().join("named").exists());
}
