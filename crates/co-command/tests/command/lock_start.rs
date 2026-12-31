//! How a program of `co` starts under the lock.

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

/// Breaks: start a second lock below the one that the process runs under, which macOS refuses, whichever of the two that is; or
/// start without a lock where none holds it, or its files are missing.
#[test]
fn a_program_starts_under_one_lock_alone() -> Result<(), Box<dyn Error>> {
    let argv = vec!["co".to_owned(), "hook".to_owned()];
    for (closed, is_held) in [
        (&[][..], false),
        (&["sign", "sign-read"][..], true),
        (&["sign-read"][..], true),
    ] {
        let home = tempfile::tempdir()?;
        let folder = LockFolder::of(&Home::at(home.path()))?;
        assert!(folder.holding(argv.clone()).is_err());
        let lock = "on = true\nwho = { all-but = [] }\nplaces = [\"~/closed\"]\n";
        folder.lay(&toml::from_str::<Lock>(lock)?)?;
        let files = folder.script();
        let files = files.parent().ok_or("a folder")?;
        // As a lock closes them.
        for sign in closed {
            fs::set_permissions(files.join(sign), Permissions::from_mode(0o0))?;
        }
        let words = folder.holding(argv.clone())?;
        assert!(words.ends_with(&argv), "{words:?}");
        assert_eq!(words.len() == argv.len(), is_held, "{closed:?}: {words:?}");
    }
    Ok(())
}
