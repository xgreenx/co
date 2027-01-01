//! A folder held open leads to its own files, whatever a path to it leads to.

use std::{
    ffi::OsStr,
    fs,
    io::{
        ErrorKind,
        Read as _,
    },
    os::unix::fs::{
        PermissionsExt as _,
        symlink,
    },
    path::Path,
    time::{
        Duration,
        SystemTime,
    },
};

use co_sys::PlainFolder;

/// Breaks: follow a link at the last part of the path or at one above it; or take a part that leads upwards, or a whole
/// path.
#[test]
fn no_part_below_the_base_is_a_link() {
    let root = tempfile::tempdir().expect("a folder");
    let base = root.path().join("base");
    fs::create_dir_all(base.join("own/files")).expect("the folders");
    symlink(base.join("own/files"), base.join("own/last")).expect("a link");
    symlink(base.join("own"), base.join("above")).expect("a link");
    PlainFolder::below(&base, Path::new("own/files")).expect("it opens");
    for led in ["own/last", "above/files", "own/../own/files"] {
        assert!(PlainFolder::below(&base, Path::new(led)).is_err(), "{led}");
    }
    let whole = PlainFolder::below(&base, &base.join("own/files"));
    assert_eq!(
        whole.expect_err("a whole path").kind(),
        ErrorKind::InvalidInput
    );
    let missing = PlainFolder::below(&base, Path::new("own/none"));
    assert_eq!(missing.expect_err("no folder").kind(), ErrorKind::NotFound);
}

/// Breaks: go by the path again for a file, its time, its name or its end; follow a link in the folder; or call a folder a file.
#[test]
fn a_held_folder_stays_the_one_that_was_opened() {
    let root = tempfile::tempdir().expect("a folder");
    let (path, moved) = (root.path().join("files"), root.path().join("moved"));
    fs::create_dir_all(path.join("deep")).expect("the folders");
    fs::write(path.join("one"), "mine").expect("a file");
    symlink("one", path.join("link")).expect("a link");
    let held = PlainFolder::below(root.path(), Path::new("files")).expect("it opens");
    fs::rename(&path, &moved).expect("it moves");
    fs::create_dir(&path).expect("another folder");
    fs::write(path.join("one"), "other").expect("a file");

    let one = OsStr::new("one");
    let mut text = String::new();
    let file = held
        .open_plain(one)
        .expect("it opens")
        .expect("a regular file");
    (&file).read_to_string(&mut text).expect("it is read");
    assert_eq!(text, "mine");
    assert_eq!(
        held.open_plain("link".as_ref())
            .expect_err("a link")
            .raw_os_error(),
        Some(libc::ELOOP)
    );
    assert!(
        held.open_plain("deep".as_ref())
            .expect("it opens")
            .is_none()
    );

    let hour = SystemTime::UNIX_EPOCH + Duration::from_secs(3600);
    file.set_modified(hour).expect("its time");
    assert_eq!(held.written(one).expect("its time"), Some(hour));
    assert_eq!(held.written("deep".as_ref()).expect("it stands"), None);

    held.rename(one, "two".as_ref()).expect("another name");
    held.rename("two".as_ref(), one).expect("its name again");
    assert!(moved.join("one").exists() && !path.join("two").exists());

    held.remove(one).expect("it goes");
    let mut names = held.names().expect("the names");
    names.sort();
    assert_eq!(names, ["deep", "link"]);
    assert!(path.join("one").exists());
}

/// Breaks: go by the path again for a write; follow a link at the file or above it; keep what a longer file held; or
/// leave the spare file behind.
#[test]
fn a_held_folder_is_written_through_no_link() {
    let root = tempfile::tempdir().expect("a folder");
    let (path, moved) = (root.path().join("deep/files"), root.path().join("moved"));
    let held = PlainFolder::made_below(root.path(), Path::new("deep/files"))
        .expect("the folders are made");
    let outside = root.path().join("outside");
    fs::write(&outside, "theirs").expect("a file");
    symlink(&outside, path.join("link")).expect("a link");
    fs::rename(&path, &moved).expect("it moves");
    fs::create_dir(&path).expect("another folder");

    let (one, link) = (OsStr::new("one"), OsStr::new("link"));
    held.append(one, b"a line\n").expect("it is made");
    held.append(one, b"more\n").expect("it grows");
    let text = || fs::read_to_string(moved.join("one")).expect("it is read");
    assert_eq!(text(), "a line\nmore\n");
    held.cut(one, 7).expect("it is cut");
    assert_eq!(text(), "a line\n");
    held.replace(one, ".spare-", b"new").expect("it is another");
    assert_eq!(text(), "new");

    assert!(held.append(link, b"x").is_err());
    assert!(held.cut(link, 0).is_err());
    let second = OsStr::new("second");
    fs::hard_link(&outside, moved.join(second)).expect("a second name");
    assert!(held.append(second, b"x").is_err());
    assert!(held.cut(second, 0).is_err());
    held.replace(second, ".spare-", b"own")
        .expect("the name is another file's");
    held.replace_as(link, ".spare-", b"own", 0o755)
        .expect("the link goes");
    let own = fs::symlink_metadata(moved.join("link")).expect("the file");
    assert!(own.is_file());
    assert_eq!(own.permissions().mode() & 0o777, 0o755);
    assert_eq!(fs::read_to_string(&outside).expect("it stands"), "theirs");
    let mut names = held.names().expect("the names");
    names.sort();
    assert_eq!(names, ["link", "one", "second"]);
    assert_eq!(fs::read_dir(&path).expect("it stands").count(), 0);

    symlink(&moved, root.path().join("led")).expect("a link");
    assert!(PlainFolder::made_below(root.path(), Path::new("led/new")).is_err());
    assert!(!moved.join("new").exists());
}

/// Break: delete a folder that holds something.
#[test]
fn only_an_empty_folder_goes() {
    let root = tempfile::tempdir().expect("a folder");
    fs::create_dir_all(root.path().join("full/one")).expect("the folders");
    let held = PlainFolder::below(root.path(), Path::new("full")).expect("it opens");
    let above = PlainFolder::below(root.path(), Path::new("")).expect("it opens");
    let gone = |folder: &PlainFolder, name: &str| folder.remove_empty(name.as_ref());
    assert!(!gone(&above, "full").expect("it is looked at"));
    assert!(gone(&held, "one").expect("it goes"));
    assert!(gone(&above, "full").expect("it goes"));
}
