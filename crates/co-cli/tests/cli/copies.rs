//! The folder of the daemon's copies, and what an older version left beside it.

use std::error::Error;
use std::fs;
use std::os::unix::fs::symlink;

use co_cli::cmd::daemon::copies::{CopyUse, StateCopies, Unmoved};
use tempfile::TempDir;

/// The folders of version 0.8, by their use.
const OLD: [(CopyUse, &str); 7] = [
    (CopyUse::Conflicts, "mirrors"),
    (CopyUse::Programs, "program-mirrors"),
    (CopyUse::Presses, "pressed-mirrors"),
    (CopyUse::Callers, "traced-mirrors"),
    (CopyUse::Compares, "compared"),
    (CopyUse::Runs, "run-heads"),
    (CopyUse::Reverts, "reverts"),
];

/// Breaks: leave out a use; give two uses one folder.
#[test]
fn each_old_folder_goes_to_its_use_with_what_it_holds() -> Result<(), Box<dyn Error>> {
    let state = TempDir::new()?;
    for (_, old) in OLD {
        fs::create_dir(state.path().join(old))?;
        fs::write(state.path().join(old).join("held"), old)?;
    }
    let copies = StateCopies::of(state.path().to_owned());

    assert!(copies.take_over().is_empty());

    for (used, old) in OLD {
        assert_eq!(fs::read_to_string(copies.at(used).join("held"))?, old);
        assert!(!state.path().join(old).exists(), "{old}");
    }
    assert!(copies.take_over().is_empty());
    Ok(())
}

/// Break: take a folder for an older version's that none of them made.
#[test]
fn a_use_that_no_older_version_has_takes_no_folder() -> Result<(), Box<dyn Error>> {
    let state = TempDir::new()?;
    fs::create_dir(state.path().join("names"))?;
    let copies = StateCopies::of(state.path().to_owned());
    assert!(copies.take_over().is_empty());
    assert!(!copies.at(CopyUse::Names).exists());
    assert!(state.path().join("names").is_dir());
    Ok(())
}

/// Break: make the folder before there is anything to move.
#[test]
fn a_new_state_stays_as_it_is() -> Result<(), Box<dyn Error>> {
    let state = TempDir::new()?;
    assert!(StateCopies::of(state.path().to_owned()).take_over().is_empty());
    assert_eq!(fs::read_dir(state.path())?.count(), 0);
    Ok(())
}

/// Break: rename without a look at the new place, which replaces an empty folder.
#[test]
fn where_both_stand_the_new_one_counts_and_the_old_one_stays() -> Result<(), Box<dyn Error>> {
    let state = TempDir::new()?;
    let copies = StateCopies::of(state.path().to_owned());
    let (old, new) = (state.path().join("mirrors"), copies.at(CopyUse::Conflicts));
    fs::create_dir_all(&new)?;
    fs::create_dir(&old)?;
    fs::write(old.join("held"), "old")?;
    fs::create_dir(state.path().join("compared"))?;

    let unmoved = copies.take_over();

    let [
        Unmoved::Both {
            old: named,
            new: counts,
        },
    ] = unmoved.as_slice()
    else {
        panic!("{unmoved:?}");
    };
    assert_eq!((named, counts), (&old, &new));
    assert_eq!(fs::read_dir(&new)?.count(), 0);
    assert!(old.join("held").exists());
    assert!(copies.at(CopyUse::Compares).is_dir(), "the others go on");
    Ok(())
}

/// Break: follow the link.
#[test]
fn a_link_in_an_old_folder_s_place_is_not_taken() -> Result<(), Box<dyn Error>> {
    let (state, elsewhere) = (TempDir::new()?, TempDir::new()?);
    symlink(elsewhere.path(), state.path().join("mirrors"))?;
    let copies = StateCopies::of(state.path().to_owned());

    let unmoved = copies.take_over();

    assert!(
        matches!(unmoved.as_slice(), [Unmoved::NoFolder(at)] if at.ends_with("mirrors")),
        "{unmoved:?}"
    );
    assert!(copies.at(CopyUse::Conflicts).symlink_metadata().is_err());
    Ok(())
}

/// Break: look at the old folders alone.
#[test]
fn nothing_moves_through_a_link_in_the_new_folder_s_place() -> Result<(), Box<dyn Error>> {
    let (state, elsewhere) = (TempDir::new()?, TempDir::new()?);
    symlink(elsewhere.path(), state.path().join("copies"))?;
    fs::create_dir(state.path().join("mirrors"))?;

    let unmoved = StateCopies::of(state.path().to_owned()).take_over();

    assert!(
        matches!(unmoved.as_slice(), [Unmoved::NoFolder(at)] if at.ends_with("copies")),
        "{unmoved:?}"
    );
    assert!(state.path().join("mirrors").is_dir());
    assert_eq!(fs::read_dir(elsewhere.path())?.count(), 0);
    Ok(())
}
