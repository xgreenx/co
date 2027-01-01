//! What a company that starts from the sample can run for the tests of its projects.

use std::{
    collections::BTreeSet,
    fs,
    path::Path,
};

use co_callers::{
    Files,
    OwnTests,
};
use co_core::{
    Build,
    System,
};
use co_fixtures::github::Repo as _;
use co_run::Lanes;

/// Break: have a merge ask for a command that the queue of a new company refuses to start.
#[test]
fn the_sample_starts_each_command_that_a_merge_asks_for() {
    let project = tempfile::tempdir().expect("a folder");
    let root = project.path();
    root.init("main");
    let package = r#"{"scripts":{"test":"node --test"}}"#;
    for (file, text) in [
        ("Cargo.toml", ""),
        ("contracts/foundry.toml", ""),
        ("npm/package.json", package),
        ("pnpm/package.json", package),
        ("pnpm/pnpm-lock.yaml", ""),
        ("yarn/package.json", package),
        ("yarn/yarn.lock", ""),
        ("bun/package.json", package),
        ("bun/bun.lock", ""),
    ] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().expect("its folder")).expect("a folder");
        fs::write(path, text).expect("a file");
    }
    let commit = root.commit_all("its projects");
    let asked = OwnTests::of(&Files {
        clone: root,
        commit: &commit.parse().expect("a commit"),
        runner: &System::default(),
    });
    let asked: BTreeSet<String> = asked
        .expect("the commands")
        .own
        .into_iter()
        .map(|own| own.command)
        .collect();
    assert_eq!(asked.len(), 6, "{asked:?}");

    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sample/build");
    let lanes = Lanes::of(&Build::at(sample)).expect("the sample's queue");
    for command in asked {
        let words: Vec<String> = command.split(' ').map(str::to_owned).collect();
        lanes.admits(&words).expect("the queue starts it");
    }
}
