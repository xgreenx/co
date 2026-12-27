//! A regular file is opened by its path, never through a link, and a line added to one stays whole.

use std::{
    fs,
    io::{
        ErrorKind,
        Read as _,
    },
    os::unix::fs::{
        PermissionsExt as _,
        symlink,
    },
};

use co_sys::{
    OpenedFile as _,
    PlainFile as _,
};

/// Break: open without `O_NOFOLLOW`, or leave out the look at the file's kind.
#[test]
fn only_a_regular_file_opens_and_no_link_to_one() {
    let root = tempfile::tempdir().expect("a folder");
    let file = root.path().join("file");
    fs::write(&file, "text").expect("it is written");
    let mut text = String::new();
    let opened = file.open_plain().expect("it opens");
    opened
        .expect("a regular file")
        .read_to_string(&mut text)
        .expect("it is read");
    assert_eq!(text, "text");

    assert!(root.path().open_plain().expect("a folder opens").is_none());

    let link = root.path().join("link");
    symlink(&file, &link).expect("a link");
    assert_eq!(
        link.open_plain().expect_err("a link").raw_os_error(),
        Some(libc::ELOOP)
    );

    let missing = root.path().join("missing").open_plain();
    assert_eq!(missing.expect_err("no file").kind(), ErrorKind::NotFound);
}

/// Break: name the path it was opened by, and a folder made a link since leads past a check of it.
#[test]
fn an_opened_file_says_where_it_lies() {
    let root = tempfile::tempdir().expect("a folder");
    let real = root
        .path()
        .canonicalize()
        .expect("it is there")
        .join("real");
    fs::create_dir(&real).expect("a folder");
    fs::write(real.join("file"), "text").expect("it is written");
    let link = root.path().join("link");
    symlink(&real, &link).expect("a link");
    let opened = link
        .join("file")
        .open_plain()
        .expect("it opens")
        .expect("a regular file");
    assert_eq!(opened.real_path().expect("its path"), real.join("file"));
}

/// Break: make the file with the permissions a new one gets by itself, or open it without `append`.
#[test]
fn a_line_is_added_to_a_file_of_the_user_s_own() {
    let root = tempfile::tempdir().expect("a folder");
    let file = root.path().join("own").join("log");
    file.append_line(b"one".to_vec()).expect("the file is made");
    file.append_line(b"two".to_vec()).expect("it is added to");
    assert_eq!(fs::read_to_string(&file).expect("it is read"), "one\ntwo\n");
    assert_eq!(
        fs::metadata(&file).expect("it stands").permissions().mode() & 0o777,
        0o600
    );
}
