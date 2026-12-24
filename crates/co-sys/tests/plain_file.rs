//! A regular file is opened by its path, never through a link, and a line added to one stays whole.

use std::fs;
use std::io::{ErrorKind, Read as _};
use std::os::unix::fs::symlink;

use co_sys::PlainFile as _;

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
    assert_eq!(link.open_plain().expect_err("a link").raw_os_error(), Some(libc::ELOOP));

    let missing = root.path().join("missing").open_plain();
    assert_eq!(missing.expect_err("no file").kind(), ErrorKind::NotFound);
}
