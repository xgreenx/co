//! What the daemon's clean-up may not delete, by the lock of the members' commands.

use std::{
    error::Error,
    fs,
    os::unix::fs::symlink,
};

use co_cli::cmd::daemon::removable::LockedPaths;
use co_core::Build;
use co_disk::Closes as _;

/// Breaks: close nothing; read the closed places alone and not the kept ones; or leave out where a link in the way leads.
#[test]
fn the_places_of_the_lock_are_closed_to_the_clean_up() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let home = fs::canonicalize(folder.path())?;
    for place in ["build", "elsewhere/shut", "kept", "open"] {
        fs::create_dir_all(home.join(place))?;
    }
    symlink(home.join("elsewhere"), home.join("led"))?;
    let locked = LockedPaths {
        build: Build::at(home.join("build")),
        home: home.clone(),
    };
    let lock = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = [\"~/led/shut\"]\nkept = [\"~/kept\"]\n";
    fs::write(home.join("build/shell.toml"), lock)?;
    let closed = locked.closed()?;
    let is_closed = |path: &str| closed(&home.join(path));
    assert_eq!(
        [
            "led/shut/key",
            "elsewhere/shut/key",
            "kept/file",
            "open/file"
        ]
        .map(is_closed),
        [true, true, true, false]
    );

    fs::write(home.join("build/shell.toml"), "[lock")?;
    assert!(locked.closed().is_err(), "a lock that does not read");
    fs::write(home.join("build/shell.toml"), "")?;
    assert!(!locked.closed()?(&home.join("led/shut/key")), "no lock");
    Ok(())
}
