//! co's last commit against the branch before each write: a commit beside co that only added goes on, one that took
//! what co wrote stops every write, naming the commit, its author, the file and co's last commit.

use std::fs;

use co_fixtures::store::GitStore;
use co_store::store::{MARK, Store, StoreError};

/// One write of co's: a line on the reminders' log.
fn written(store: &Store, line: &str) -> Result<(), StoreError> {
    store.log("reminders", "reminder", |_| Ok::<_, StoreError>(vec![line.to_owned()]))
}

/// git as one runs it beside co: no hook stops it, as none stops co itself.
fn beside(fixture: &GitStore, args: &[&str]) -> String {
    fixture.git(&[&["-c", "core.hooksPath=/dev/null"], args].concat())
}

/// The reminders' log, the file the writes append to.
fn log_path(fixture: &GitStore) -> String {
    let listed = fixture.git(&["ls-files", "reminders"]);
    listed.lines().next().expect("the reminders' log").to_owned()
}

/// Breaks: stop at any head but the mark, and a write after co died between its commit and the mark stops too; or
/// leave the mark behind, and each write compares again.
#[test]
fn a_commit_that_only_added_lines_moves_the_mark_and_the_write_goes_on() {
    let fixture = GitStore::open();
    let store = fixture.store();
    written(&store, "{\"n\": 1}").expect("the first write");
    assert_eq!(fixture.git(&["rev-parse", MARK]), fixture.git(&["rev-parse", "HEAD"]));
    let path = log_path(&fixture);
    let held = fs::read_to_string(fixture.root().join(&path)).expect("the log");
    fs::write(fixture.root().join(&path), format!("{held}{{\"n\": 2}}\n")).expect("a line more");
    beside(&fixture, &["commit", "-q", "-am", "a line more"]);

    written(&store, "{\"n\": 3}").expect("the write after");

    assert_eq!(fixture.git(&["rev-parse", MARK]), fixture.git(&["rev-parse", "HEAD"]));
    let now = fs::read_to_string(fixture.root().join(&path)).expect("the log");
    assert!(now.ends_with("{\"n\": 2}\n{\"n\": 3}\n"), "{now}");
}

/// Breaks: let `settle` set the files back, as it did before the mark, and the lines since the older tree are gone;
/// or name another commit than co's last.
#[test]
fn an_older_tree_committed_on_top_stops_every_write_naming_co_s_last_commit() {
    let fixture = GitStore::open();
    let store = fixture.store();
    written(&store, "{\"n\": 1}").expect("the first write");
    let older = fixture.head();
    written(&store, "{\"n\": 2}").expect("the second write");
    let last = fixture.head();
    let tree = fixture.git(&["rev-parse", &format!("{older}^{{tree}}")]);
    let copy = beside(&fixture, &["commit-tree", tree.trim(), "-p", &last, "-m", "copy"]);
    beside(&fixture, &["update-ref", "refs/heads/tasks", copy.trim()]);

    let refused = written(&store, "{\"n\": 3}");

    let Err(StoreError::Foreign { head, path, mark, .. }) = &refused else {
        panic!("{refused:?}")
    };
    assert_eq!(
        (head.as_str(), path.as_str(), mark.as_str()),
        (copy.trim(), log_path(&fixture).as_str(), last.as_str())
    );
    assert_eq!(fixture.head(), copy.trim(), "nothing more was committed");
    assert!(
        matches!(written(&store, "{\"n\": 4}"), Err(StoreError::Foreign { .. })),
        "nor at the next write"
    );
}

/// Break: compare only commits that come after the mark, and a branch set back to an older commit passes.
#[test]
fn a_branch_set_back_to_an_older_commit_stops() {
    let fixture = GitStore::open();
    let store = fixture.store();
    written(&store, "{\"n\": 1}").expect("the first write");
    let older = fixture.head();
    written(&store, "{\"n\": 2}").expect("the second write");
    beside(&fixture, &["reset", "-q", "--hard", &older]);

    let refused = written(&store, "{\"n\": 3}");

    assert!(matches!(refused, Err(StoreError::Foreign { .. })), "{refused:?}");
}

/// Break: compare against a mark that is no commit, and a store whose mark was lost never writes again.
#[test]
fn a_mark_that_names_no_commit_takes_the_head() {
    let fixture = GitStore::open();
    let store = fixture.store();
    written(&store, "{\"n\": 1}").expect("the first write");
    let ref_file = fixture.root().join(".git").join(MARK);
    fs::write(&ref_file, "0123456789012345678901234567890123456789\n").expect("a mark of no commit");

    written(&store, "{\"n\": 2}").expect("the write");

    assert_eq!(fixture.git(&["rev-parse", MARK]), fixture.git(&["rev-parse", "HEAD"]));
}

/// Break: keep the refusal once the manager moved the mark, and the store stays shut.
#[test]
fn the_manager_keeps_a_head_by_moving_the_mark() {
    let fixture = GitStore::open();
    let store = fixture.store();
    written(&store, "{\"n\": 1}").expect("the first write");
    let older = fixture.head();
    written(&store, "{\"n\": 2}").expect("the second write");
    beside(&fixture, &["reset", "-q", "--hard", &older]);
    assert!(written(&store, "{\"n\": 3}").is_err());

    fixture.git(&["update-ref", MARK, &older]);

    written(&store, "{\"n\": 3}").expect("the write once the manager kept the head");
}
