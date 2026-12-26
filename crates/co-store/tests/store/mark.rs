//! co's last commit against the branch before each write: a commit beside co that only added goes on, one that took
//! what co wrote stops every write, naming the commit, its author, the file and co's last commit.

use std::fs;

use co_fixtures::store::GitStore;
use co_store::store::{
    MARK,
    Store,
    StoreError,
};

/// A store that co writes to.
trait Reminds {
    /// One write of co's: a line on the reminders' log.
    fn remind(&self, line: &str) -> Result<(), StoreError>;
}

impl Reminds for Store {
    fn remind(&self, line: &str) -> Result<(), StoreError> {
        self.log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec![line.to_owned()])
        })
    }
}

/// A store's folder that git is run in beside co.
trait BesideCo {
    /// git as one runs it beside co: no hook stops it, as none stops co itself.
    fn beside(&self, args: &[&str]) -> String;

    /// The reminders' log, the file the writes append to.
    fn log_path(&self) -> String;
}

impl BesideCo for GitStore {
    fn beside(&self, args: &[&str]) -> String {
        self.git(&[&["-c", "core.hooksPath=/dev/null"], args].concat())
    }

    fn log_path(&self) -> String {
        let listed = self.git(&["ls-files", "reminders"]);
        listed
            .lines()
            .next()
            .expect("the reminders' log")
            .to_owned()
    }
}

/// Breaks: stop at any head but the mark, and a write after co died between its commit and the mark stops too; or
/// leave the mark behind, and each write compares again.
#[test]
fn a_commit_that_only_added_lines_moves_the_mark_and_the_write_goes_on() {
    let fixture = GitStore::open();
    let store = fixture.store();
    store.remind("{\"n\": 1}").expect("the first write");
    assert_eq!(
        fixture.git(&["rev-parse", MARK]),
        fixture.git(&["rev-parse", "HEAD"])
    );
    let path = fixture.log_path();
    let held = fs::read_to_string(fixture.root().join(&path)).expect("the log");
    fs::write(fixture.root().join(&path), format!("{held}{{\"n\": 2}}\n"))
        .expect("a line more");
    fixture.beside(&["commit", "-q", "-am", "a line more"]);

    store.remind("{\"n\": 3}").expect("the write after");

    assert_eq!(
        fixture.git(&["rev-parse", MARK]),
        fixture.git(&["rev-parse", "HEAD"])
    );
    let now = fs::read_to_string(fixture.root().join(&path)).expect("the log");
    assert!(now.ends_with("{\"n\": 2}\n{\"n\": 3}\n"), "{now}");
}

/// Breaks: let `settle` set the files back, as it did before the mark, and the lines since the older tree are gone;
/// or name another commit than co's last.
#[test]
fn an_older_tree_committed_on_top_stops_every_write_naming_co_s_last_commit() {
    let fixture = GitStore::open();
    let store = fixture.store();
    store.remind("{\"n\": 1}").expect("the first write");
    let older = fixture.head();
    store.remind("{\"n\": 2}").expect("the second write");
    let last = fixture.head();
    let tree = fixture.git(&["rev-parse", &format!("{older}^{{tree}}")]);
    let copy = fixture.beside(&["commit-tree", tree.trim(), "-p", &last, "-m", "copy"]);
    fixture.beside(&["update-ref", "refs/heads/tasks", copy.trim()]);

    let refused = store.remind("{\"n\": 3}");

    let Err(StoreError::Foreign {
        head, path, mark, ..
    }) = &refused
    else {
        panic!("{refused:?}")
    };
    assert_eq!(
        (head.as_str(), path.as_str(), mark.as_str()),
        (copy.trim(), fixture.log_path().as_str(), last.as_str())
    );
    assert_eq!(fixture.head(), copy.trim(), "nothing more was committed");
    assert!(
        matches!(store.remind("{\"n\": 4}"), Err(StoreError::Foreign { .. })),
        "nor at the next write"
    );
}

/// Break: set the files back, or commit an edit, before the head is judged.
#[test]
fn a_refused_head_leaves_the_folder_as_it_was() {
    let fixture = GitStore::open();
    let store = fixture.store();
    store.remind("{\"n\": 1}").expect("the first write");
    let older = fixture.head();
    store.remind("{\"n\": 2}").expect("the second write");
    fixture.beside(&["reset", "-q", "--hard", &older]);
    let log = fixture.root().join(fixture.log_path());
    let left = format!(
        "{}{{\"n\": 3}}\n",
        fs::read_to_string(&log).expect("the log")
    );
    fs::write(&log, &left).expect("a line of somebody else");

    let refused = store.remind("{\"n\": 4}");

    assert!(
        matches!(refused, Err(StoreError::Foreign { .. })),
        "{refused:?}"
    );
    assert_eq!(fs::read_to_string(&log).expect("the log"), left);
    assert_eq!(fixture.head(), older, "nothing was committed");
}

/// Break: compare only commits that come after the mark, and a branch set back to an older commit passes.
#[test]
fn a_branch_set_back_to_an_older_commit_stops() {
    let fixture = GitStore::open();
    let store = fixture.store();
    store.remind("{\"n\": 1}").expect("the first write");
    let older = fixture.head();
    store.remind("{\"n\": 2}").expect("the second write");
    fixture.beside(&["reset", "-q", "--hard", &older]);

    let refused = store.remind("{\"n\": 3}");

    assert!(
        matches!(refused, Err(StoreError::Foreign { .. })),
        "{refused:?}"
    );
}

/// Break: compare against a mark that is no commit, and a store whose mark was lost never writes again.
#[test]
fn a_mark_that_names_no_commit_takes_the_head() {
    let fixture = GitStore::open();
    let store = fixture.store();
    store.remind("{\"n\": 1}").expect("the first write");
    let ref_file = fixture.root().join(".git").join(MARK);
    fs::write(&ref_file, "0123456789012345678901234567890123456789\n")
        .expect("a mark of no commit");

    store.remind("{\"n\": 2}").expect("the write");

    assert_eq!(
        fixture.git(&["rev-parse", MARK]),
        fixture.git(&["rev-parse", "HEAD"])
    );
}

/// Break: keep the refusal once the manager moved the mark, and the store stays shut.
#[test]
fn the_manager_keeps_a_head_by_moving_the_mark() {
    let fixture = GitStore::open();
    let store = fixture.store();
    store.remind("{\"n\": 1}").expect("the first write");
    let older = fixture.head();
    store.remind("{\"n\": 2}").expect("the second write");
    fixture.beside(&["reset", "-q", "--hard", &older]);
    assert!(store.remind("{\"n\": 3}").is_err());

    fixture.git(&["update-ref", MARK, &older]);

    store
        .remind("{\"n\": 3}")
        .expect("the write once the manager kept the head");
}

/// A task's event committed by co without the mark: co ended between its commit and the mark, or a process of the older
/// co still wrote during an update. Its `status.md`, written anew from the log, loses nothing. Break: count any change
/// of a file co writes anew as a loss, and every write of the store stops.
#[test]
fn a_verdict_committed_without_the_mark_lets_the_next_write_go_on() {
    let fixture = GitStore::open();
    let store = fixture.store();
    let folder = fixture.root().join("T-0001");
    fs::create_dir_all(&folder).expect("the task's folder");
    fs::write(folder.join("events.jsonl"), "{\"n\": 1}\n").expect("the log");
    fs::write(folder.join("status.md"), "open\n").expect("the status");
    fixture.beside(&["add", "-A"]);
    fixture.beside(&["commit", "-q", "-m", "a task"]);
    store.remind("{\"n\": 1}").expect("the first write");

    fs::write(folder.join("events.jsonl"), "{\"n\": 1}\n{\"n\": 2}\n")
        .expect("a line more");
    fs::write(folder.join("status.md"), "approved\n").expect("the status anew");
    fixture.beside(&["commit", "-q", "-am", "a verdict"]);

    store.remind("{\"n\": 2}").expect("the write after");
}

/// The message log renamed with the lines it took since the mark, and a new one begun in its place, lost nothing.
/// Break: take a log shorter at its path for a loss whatever a file added since holds.
#[test]
fn a_message_log_renamed_and_begun_anew_lets_the_next_write_go_on() {
    let fixture = GitStore::open();
    let store = fixture.store();
    let messages = fixture.root().join("messages");
    fs::create_dir_all(&messages).expect("the messages' folder");
    fs::write(messages.join("current.jsonl"), "{\"m\": 1}\n").expect("the message log");
    fixture.beside(&["add", "-A"]);
    fixture.beside(&["commit", "-q", "-m", "a message"]);
    store.remind("{\"n\": 1}").expect("the first write");

    fs::write(messages.join("0001.jsonl"), "{\"m\": 1}\n{\"m\": 2}\n")
        .expect("the log as it was renamed");
    fs::write(messages.join("current.jsonl"), "{\"m\": 3}\n")
        .expect("the log begun anew");
    fixture.beside(&["add", "-A"]);
    fixture.beside(&["commit", "-q", "-m", "the log rolled over"]);

    store.remind("{\"n\": 2}").expect("the write after");
}

/// A message log cut short, its old text in a file added in another folder, lost its lines: logs roll over in their own
/// folder. Break: let a file added anywhere keep a log, and the cut goes on unseen.
#[test]
fn a_log_cut_short_is_kept_by_no_file_added_in_another_folder() {
    let fixture = GitStore::open();
    let store = fixture.store();
    let messages = fixture.root().join("messages");
    fs::create_dir_all(&messages).expect("the messages' folder");
    fs::write(messages.join("current.jsonl"), "{\"m\": 1}\n").expect("the message log");
    fixture.beside(&["add", "-A"]);
    fixture.beside(&["commit", "-q", "-m", "a message"]);
    store.remind("{\"n\": 1}").expect("the first write");
    let elsewhere = fixture.root().join("notes");
    fs::create_dir_all(&elsewhere).expect("another folder");
    fs::write(elsewhere.join("copy.jsonl"), "{\"m\": 1}\n")
        .expect("the old text elsewhere");
    fs::write(messages.join("current.jsonl"), "").expect("the log cut short");
    fixture.beside(&["add", "-A"]);
    fixture.beside(&["commit", "-q", "-m", "cut"]);

    let refused = store.remind("{\"n\": 2}");

    let Err(StoreError::Foreign { path, .. }) = &refused else {
        panic!("{refused:?}")
    };
    assert_eq!(path, "messages/current.jsonl");
}

/// An older tree of a task committed on top stops at its log, though its `status.md` differs too. Break: let any file
/// co writes anew decide, and the refusal names the status in place of the log that lost its lines.
#[test]
fn an_older_task_committed_on_top_stops_at_its_log() {
    let fixture = GitStore::open();
    let store = fixture.store();
    let folder = fixture.root().join("T-0001");
    fs::create_dir_all(&folder).expect("the task's folder");
    fs::write(folder.join("events.jsonl"), "{\"n\": 1}\n").expect("the log");
    fs::write(folder.join("status.md"), "open\n").expect("the status");
    fixture.beside(&["add", "-A"]);
    fixture.beside(&["commit", "-q", "-m", "a task"]);
    let older = fixture.head();
    store.remind("{\"n\": 1}").expect("the first write");
    fs::write(folder.join("events.jsonl"), "{\"n\": 1}\n{\"n\": 2}\n")
        .expect("a line more");
    fs::write(folder.join("status.md"), "approved\n").expect("the status anew");
    fixture.beside(&["commit", "-q", "-am", "a verdict"]);
    store.remind("{\"n\": 2}").expect("the second write");
    let last = fixture.head();
    let tree = fixture.git(&["rev-parse", &format!("{older}^{{tree}}")]);
    let copy = fixture.beside(&["commit-tree", tree.trim(), "-p", &last, "-m", "copy"]);
    fixture.beside(&["update-ref", "refs/heads/tasks", copy.trim()]);

    let refused = store.remind("{\"n\": 3}");

    let Err(StoreError::Foreign { path, .. }) = &refused else {
        panic!("{refused:?}")
    };
    assert_eq!(path, "T-0001/events.jsonl");
}
