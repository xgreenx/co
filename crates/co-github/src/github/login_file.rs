//! The file `gh` keeps the user's login in, and a `gh` that starts where it is closed.

use std::{
    ffi::OsStr,
    fs::File,
    io::ErrorKind,
    path::Path,
};

use co_core::Env;

/// A folder without settings, for a gh that may not open the user's: it ends at a `hosts.yml` that it cannot read, with a
/// token in its environment too.
const NO_SETTINGS: &str = "/var/empty";

/// What an environment says of `gh`'s login file.
pub trait LoginFile {
    /// Whether the file, in the home this environment names, is closed to this process.
    fn login_closed(&self) -> bool;

    /// The environment for a gh that starts where the file is closed too: it then reads no settings.
    #[must_use]
    fn past_closed_login(self) -> Self;
}

impl LoginFile for Env {
    fn login_closed(&self) -> bool {
        let home = self
            .0
            .get(OsStr::new("HOME"))
            .filter(|home| !home.is_empty());
        let login = home.map(|home| Path::new(home).join(".config/gh/hosts.yml"));
        login.is_some_and(|login| {
            File::open(login)
                .is_err_and(|error| error.kind() == ErrorKind::PermissionDenied)
        })
    }

    fn past_closed_login(mut self) -> Env {
        if self.login_closed() {
            self.0.insert("GH_CONFIG_DIR".into(), NO_SETTINGS.into());
        }
        self
    }
}
