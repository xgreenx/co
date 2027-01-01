//! The folder of the acts' locks, which two versions of `co` share.

use std::{
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::PermissionsExt as _,
    path::Path,
};

use co_core::{
    Home,
    daemon::StoreId,
};
use co_github::ActsFolder;
use tempfile::TempDir;

/// A store's id.
fn id() -> StoreId {
    "0123456789abcdef0123456789abcdef".parse().expect("an id")
}

/// Break: put it in the daemon's folder, which a lock may keep from the command that merges.
#[test]
fn what_a_merging_command_writes_lies_beside_the_daemon_s_folder() {
    let (home, id) = (Home::at("/Users/someone"), id());
    let folder = ActsFolder::of(&home, &id);
    let path = format!("/Users/someone/.local/state/co/acts/{}", id.as_str());
    assert_eq!(folder.path(), Path::new(&path));
    assert!(!folder.path().starts_with(home.state_dir(&id)));
}

/// Two versions of `co` may run beside each other while one replaces the other. Break: leave no link, and the older one takes
/// its locks where the newer one never looks.
#[test]
fn the_locks_of_acts_move_with_what_is_in_them_and_are_found_at_both_places() {
    let (at, id) = (TempDir::new().expect("a home"), id());
    let home = Home::at(at.path());
    let folder = ActsFolder::of(&home, &id);
    let before = home.state_dir(&id).join("acts");
    fs::create_dir_all(&before).expect("the older folder");
    fs::write(before.join("held"), "").expect("a lock");

    let locks = folder.locks().expect("they move");
    assert_eq!(folder.locks().expect("they stand"), locks);

    assert!(locks.starts_with(folder.path()));
    assert!(locks.join("held").exists());
    fs::create_dir_all(&before).expect("the older one lays its folder at each lock");
    fs::write(before.join("later"), "").expect("a lock of the older one");
    assert!(locks.join("later").exists());
}

/// Breaks: lay the link only as the folder moves; take the link for the older folder, and it moves to name itself; or fail
/// where the daemon's folder is kept from the command.
#[test]
fn the_locks_of_acts_are_found_at_both_places_whatever_was_cut_off_or_cleared() {
    let (at, id) = (TempDir::new().expect("a home"), id());
    let home = Home::at(at.path());
    let folder = ActsFolder::of(&home, &id);
    let state = home.state_dir(&id);
    let before = state.join("acts");
    let stand = |case: &str| {
        let locks = folder.locks().expect(case);
        fs::write(locks.join(case), "").expect(case);
        assert!(before.join(case).exists(), "{case}");
    };

    folder.locks().expect("no daemon ran yet");
    fs::create_dir_all(&state).expect("the daemon's folder");
    stand("no older folder");
    fs::remove_file(&before).expect("the link");
    stand("moved without its link");
    fs::remove_dir_all(folder.path()).expect("the locks");
    stand("cleared by hand");

    fs::remove_file(&before).expect("the link");
    let with = |mode| fs::set_permissions(&state, Permissions::from_mode(mode));
    with(0o500).expect("kept");
    let kept = folder.locks();
    with(0o700).expect("free");
    kept.expect("a command that may not write there has its lock");
}
