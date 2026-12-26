//! A copy of the store for a trial: its last commit in a repository of its own, from which no git reaches the store.

use std::fs;

use co_fixtures::store::{
    GitStore,
    git,
};
use co_store::store::StoreError;

/// Breaks: copy the store's `.git` file, or fetch with a remote named, and the copy's commit reaches the store.
#[test]
fn a_commit_in_a_copy_leaves_the_store_as_it_was() {
    let fixture = GitStore::open();
    fs::write(fixture.root().join("plan.md"), "the plan\n").expect("a file");
    fixture.git(&["add", "-A"]);
    fixture.git(&["commit", "-q", "-m", "a plan"]);
    let before = fixture.head();
    let to = fixture.outside().join("trial");
    let copied = fixture.store().copy(&to).expect("the copy");
    assert_eq!(copied, before);
    assert_eq!(
        fs::read_to_string(to.join("plan.md")).expect("the plan's copy"),
        "the plan\n"
    );
    assert!(to.join(".git").is_dir(), "a repository of its own");
    assert_eq!(git(&to, &["remote"]), "");
    fs::write(to.join("plan.md"), "a trial's plan\n").expect("a trial's edit");
    git(&to, &["commit", "-q", "-am", "trial"]);
    git(&to, &["update-ref", "refs/heads/tasks", "HEAD~0"]);
    assert_eq!(fixture.head(), before);
    assert_eq!(
        fs::read_to_string(fixture.root().join("plan.md")).expect("the plan"),
        "the plan\n"
    );
}

/// Break: let a copy land on a folder that holds files, and the trial's files and the store's mix.
#[test]
fn a_copy_goes_only_into_a_missing_or_empty_folder() {
    let fixture = GitStore::open();
    let to = fixture.outside().join("taken");
    fs::create_dir(&to).expect("a folder");
    fs::write(to.join("notes.txt"), "someone's\n").expect("a file in it");
    let refused = fixture.store().copy(&to);
    assert!(
        matches!(refused, Err(StoreError::CopyOnto { .. })),
        "{refused:?}"
    );
    assert_eq!(
        fs::read_to_string(to.join("notes.txt")).expect("the file"),
        "someone's\n"
    );
}
