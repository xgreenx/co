//! Whether a program of `co` runs under the lock.

use std::{
    error::Error,
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::PermissionsExt as _,
};

use co_command::lock::{
    Lock,
    LockFolder,
};
use co_core::Home;

/// Breaks: take a process for a free one that either of the two locks holds, or a free one for a held one; or say that none holds
/// it where the lock's files are missing.
#[test]
fn either_lock_holds_a_program_that_runs_under_it() -> Result<(), Box<dyn Error>> {
    for (closed, is_held) in [
        (&[][..], false),
        (&["sign", "sign-read"][..], true),
        (&["sign-read"][..], true),
    ] {
        let home = tempfile::tempdir()?;
        let folder = LockFolder::of(&Home::at(home.path()))?;
        assert!(folder.holds_this().is_err());
        let lock = "on = true\nwho = { all-but = [] }\nplaces = [\"~/closed\"]\n";
        folder.lay(&toml::from_str::<Lock>(lock)?)?;
        let files = folder.script();
        let files = files.parent().ok_or("a folder")?;
        // As a lock closes them.
        for sign in closed {
            fs::set_permissions(files.join(sign), Permissions::from_mode(0o0))?;
        }
        assert_eq!(folder.holds_this()?, is_held, "{closed:?}");
    }
    Ok(())
}
