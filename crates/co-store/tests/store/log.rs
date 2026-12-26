//! A log as one commit of the tasks branch holds it: the message log's older files by number, then its current file,
//! and nothing appended since.

use std::{
    fs::{
        self,
        OpenOptions,
    },
    io::Write,
    os::unix::fs::symlink,
};

use co_fixtures::{
    github::Repo as _,
    store::GitStore,
};
use co_store::store::{
    CURRENT,
    MESSAGES,
    StoreError,
};

#[test]
fn a_log_at_a_commit_holds_the_lines_committed_by_then_older_files_first() {
    let fixture = GitStore::open();
    let folder = fixture.root().join(MESSAGES);
    fs::create_dir(&folder).expect("the messages folder");
    fs::write(folder.join("10.jsonl"), "{\"n\": 10}\n").expect("an older file");
    fs::write(folder.join("9.jsonl"), "{\"n\": 9}\n").expect("an older file");
    fs::write(folder.join(CURRENT), "{\"n\": 11}\n").expect("the current file");
    fs::write(folder.join("notes.txt"), "no log\n").expect("a file of no log");
    fs::create_dir(folder.join("8.jsonl")).expect("a folder named as a log");
    fs::write(folder.join("8.jsonl/7.jsonl"), "{\"n\": 7}\n").expect("a file inside it");
    symlink("9.jsonl", folder.join("1.jsonl")).expect("a link named as a log");
    fixture.root().commit_paths(&["."], "messages");
    let commit = fixture.head();
    let mut current = OpenOptions::new()
        .append(true)
        .open(folder.join(CURRENT))
        .expect("the current file");
    current
        .write_all(b"{\"n\": 12}\n{\"n\": 1")
        .expect("a line and a torn one");
    fs::write(folder.join("11.jsonl"), "{\"n\": 99}\n").expect("an older file since");
    let store = fixture.store();
    assert_eq!(
        store
            .read_log_at(MESSAGES, &commit)
            .expect("the log at the commit"),
        "{\"n\": 9}\n{\"n\": 10}\n{\"n\": 11}\n"
    );
    assert!(
        store
            .read_log(MESSAGES)
            .expect("the log on disk")
            .ends_with("{\"n\": 1")
    );
}

#[test]
fn a_commit_without_the_log_holds_an_empty_one_and_a_task_log_has_no_older_files() {
    let fixture = GitStore::open();
    let task = fixture.root().join("T-0001");
    fs::create_dir(&task).expect("a task's folder");
    fs::write(task.join(CURRENT), "{\"kind\": \"created\"}\n").expect("its log");
    fs::write(task.join("1.jsonl"), "{\"kind\": \"older\"}\n")
        .expect("a file named as an older log");
    fixture.root().commit_paths(&["."], "task");
    let (store, commit) = (fixture.store(), fixture.head());
    assert_eq!(
        store
            .read_log_at(MESSAGES, &commit)
            .expect("no message log"),
        ""
    );
    assert_eq!(
        store
            .read_log_at("T-0001", &commit)
            .expect("the task's log"),
        "{\"kind\": \"created\"}\n"
    );
}

/// The message log's size counts its files alone, and a folder of it that does not list is an error. Break: answer a
/// size of 0 for it.
#[test]
fn the_message_logs_size_is_its_files_and_an_error_where_its_folder_does_not_list() {
    let fixture = GitStore::open();
    let (store, folder) = (fixture.store(), fixture.root().join(MESSAGES));
    assert_eq!(store.message_bytes().expect("no message log"), 0);
    fs::create_dir(&folder).expect("its folder");
    fs::write(folder.join("1.jsonl"), "{}\n").expect("an older file");
    fs::write(folder.join(CURRENT), "{\"n\": 1}\n").expect("its current file");
    fs::write(folder.join("notes.md"), "a note\n").expect("another file");
    assert_eq!(store.message_bytes().expect("its size"), 12);
    fs::remove_dir_all(&folder).expect("no folder");
    fs::write(&folder, "").expect("a file in the folder's place");
    let unread = store.message_bytes();
    assert!(
        matches!(&unread, Err(StoreError::Io { path, .. }) if *path == folder),
        "{unread:?}"
    );
}
