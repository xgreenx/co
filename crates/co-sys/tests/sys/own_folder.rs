//! A folder made for this user is closed to everybody else.

use std::{
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::{
        PermissionsExt as _,
        symlink,
    },
};

use co_sys::OwnFolder as _;

/// Break: make the folder with the permissions a new one gets by itself, or change those of one that stands.
#[test]
fn a_new_folder_is_its_user_s_alone_and_one_that_stands_stays_as_it_is() {
    let root = tempfile::tempdir().expect("a folder");
    let above = root.path().join("above");
    let own = above.join("own");
    own.make_own().expect("it is made");
    let mode = |path| fs::metadata(path).expect("it stands").permissions().mode() & 0o777;
    assert_eq!([mode(&above), mode(&own)], [0o700, 0o700]);

    fs::set_permissions(&own, Permissions::from_mode(0o755)).expect("its permissions");
    own.make_own().expect("it stands");
    assert_eq!(mode(&own), 0o755);
}

/// Breaks: stop at a folder that a program closed; follow a link out of the folder; or fail where none stands.
#[test]
fn a_folder_with_a_closed_one_in_it_goes_and_what_a_link_leads_to_stays() {
    let root = tempfile::tempdir().expect("a folder");
    let (own, outside) = (root.path().join("own"), root.path().join("outside"));
    let shut = own.join("shut");
    fs::create_dir_all(&shut).expect("a folder");
    fs::write(shut.join("file"), "").expect("a file");
    fs::create_dir(&outside).expect("a folder");
    fs::set_permissions(&outside, Permissions::from_mode(0o500))
        .expect("its permissions");
    symlink(&outside, own.join("link")).expect("a link");
    fs::set_permissions(&shut, Permissions::from_mode(0o000)).expect("its permissions");
    own.remove_own().expect("it goes");
    assert!(!own.exists());
    let mode = fs::metadata(&outside)
        .expect("it stands")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o500);
    own.remove_own().expect("none is there");
}

/// Breaks: take what is named; leave a file, a closed folder or a link; follow the link; or fail where none stands.
#[test]
fn a_folder_keeps_what_is_named_and_nothing_else() {
    let root = tempfile::tempdir().expect("a folder");
    let (own, outside) = (root.path().join("own"), root.path().join("outside"));
    for folder in [own.join("stays/in"), own.join("shut/in"), outside.clone()] {
        fs::create_dir_all(folder).expect("a folder");
    }
    fs::write(own.join("file"), "").expect("a file");
    symlink(&outside, own.join("link")).expect("a link");
    fs::set_permissions(own.join("shut"), Permissions::from_mode(0o000))
        .expect("its permissions");
    own.keep_only(&["stays", "none"]).expect("the others go");
    let left = fs::read_dir(&own).expect("it stands");
    let left: Vec<_> = left.map(|one| one.expect("one").file_name()).collect();
    assert_eq!(left, ["stays"]);
    assert!(own.join("stays/in").exists() && outside.exists());

    let link = root.path().join("own-link");
    symlink(&outside, &link).expect("a link");
    link.keep_only(&["stays"]).expect("the link goes");
    assert!(!link.is_symlink() && outside.exists());
    link.keep_only(&[]).expect("none is there");
}
