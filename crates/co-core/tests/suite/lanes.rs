//! `lanes.toml`: what the queue starts, which reasons go ahead, and the lane of a command.

use std::fs;
use std::path::PathBuf;

use co_core::{Build, Front, Lane, Lanes};
use tempfile::TempDir;

const SETTINGS: &str = r#"
programs = ["cargo test", "cargo check", "all-tests"]

[front.pin]

[front.measurement]
alone = true

[repo."ada/engine"]
run = "build/run.sh"
"#;

fn lanes() -> Lanes {
    let folder = TempDir::new().expect("a folder");
    fs::write(folder.path().join("lanes.toml"), SETTINGS).expect("the settings");
    Build::at(folder.path()).lanes().expect("they read")
}

fn words(line: &str) -> Vec<String> {
    line.split(' ').map(str::to_owned).collect()
}

#[test]
fn only_a_listed_program_with_its_first_word_starts() {
    let lanes = lanes();
    for line in ["cargo test -p engine", "cargo check", "all-tests"] {
        assert!(lanes.admits(&words(line)).is_ok(), "{line}");
    }
    for line in [
        "cargo publish",
        "cargo +nightly test",
        "cargo",
        "forge script Deploy",
        "/usr/bin/cargo test",
        "sh -c all-tests",
    ] {
        assert!(lanes.admits(&words(line)).is_err(), "{line}");
    }
}

#[test]
fn a_run_goes_ahead_for_a_listed_reason_alone() {
    let lanes = lanes();
    assert_eq!(lanes.front("pin").ok(), Some(Front { alone: false }));
    assert_eq!(lanes.front("measurement").ok(), Some(Front { alone: true }));
    assert!(lanes.front("hurry").is_err());
}

#[test]
fn a_repository_s_runs_start_through_its_script() {
    let lanes = lanes();
    let script = |repo: &str| lanes.script(&repo.parse().expect("a repository")).cloned();
    assert_eq!(script("ada/engine"), Some(PathBuf::from("build/run.sh")));
    assert_eq!(script("ada/other"), None);
}

#[test]
fn a_company_without_the_settings_has_no_queue() {
    let folder = TempDir::new().expect("a folder");
    assert!(Build::at(folder.path()).lanes().is_err());
}

#[test]
fn tests_by_name_and_the_check_of_one_crate_are_short() {
    for line in [
        "cargo test -p engine a_name",
        "cargo test --package=engine --test suite a_name -- --exact",
        "cargo check -p engine",
    ] {
        assert_eq!(Lane::of(&words(line)), Lane::Short, "{line}");
    }
    for line in [
        "cargo test -p engine",
        "cargo test -p engine --test suite",
        "cargo test -p engine --target-dir t",
        "cargo test -p engine --manifest-path engine/Cargo.toml",
        "cargo test a_name",
        "cargo test -p engine -p wheel a_name",
        "cargo test --workspace -p engine a_name",
        "cargo check",
        "cargo build -p engine",
        "all-tests -p engine a_name",
    ] {
        assert_eq!(Lane::of(&words(line)), Lane::Main, "{line}");
    }
}
