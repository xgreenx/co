//! A path's leading `~` read as Python's `os.path.expanduser` reads it, for the App's key in `app.toml`.

use std::ffi::OsString;

use nix::unistd::{
    User,
    getuid,
};

/// A path as Python's `os.path` reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PosixPath<'a>(pub(crate) &'a str);

impl PosixPath<'_> {
    /// `os.path.expanduser`: a leading `~` as `$HOME`, set or empty, else the user database's home; `~name` as that
    /// user's home. A path with no such home stays as it is.
    pub(crate) fn expanduser(self) -> Result<String, nix::Error> {
        self.expanduser_with(std::env::var_os("HOME"))
    }

    /// `expanduser` with `$HOME` as `home`, None when unset.
    pub(crate) fn expanduser_with(
        self,
        home: Option<OsString>,
    ) -> Result<String, nix::Error> {
        let Some(rest) = self.0.strip_prefix('~') else {
            return Ok(self.0.to_owned());
        };
        let end = rest.find('/').unwrap_or(rest.len());
        let (name, tail) = rest.split_at(end);
        let user = if name.is_empty() {
            match home {
                Some(home) => Some(home.to_string_lossy().into_owned()),
                None => User::from_uid(getuid())?
                    .map(|user| user.dir.to_string_lossy().into_owned()),
            }
        } else {
            User::from_name(name)?.map(|user| user.dir.to_string_lossy().into_owned())
        };
        let Some(user) = user else {
            return Ok(self.0.to_owned());
        };
        match format!("{}{tail}", user.trim_end_matches('/')) {
            path if path.is_empty() => Ok("/".to_owned()),
            path => Ok(path),
        }
    }
}
