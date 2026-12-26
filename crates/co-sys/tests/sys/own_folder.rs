//! A folder made for this user is closed to everybody else.

use std::{
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::PermissionsExt as _,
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
