//! Where a program that launchd or git started finds cargo.

use std::{
    env,
    ffi::OsStr,
    path::PathBuf,
};

use co_core::Env;

/// An environment that starts cargo.
pub(crate) trait FindsCargo {
    /// It with the folder that rustup puts cargo into behind the others on PATH: a launchd job's own has none with it.
    fn with_cargo(self) -> Env;
}

impl FindsCargo for Env {
    fn with_cargo(mut self) -> Env {
        let named = |name: &str| {
            self.0
                .get(OsStr::new(name))
                .filter(|value| !value.is_empty())
        };
        let home = named("CARGO_HOME").map(PathBuf::from);
        let home = home.or_else(|| Some(PathBuf::from(named("HOME")?).join(".cargo")));
        let path = named("PATH").into_iter().flat_map(env::split_paths);
        // A folder with a `:` in its name can't stand on PATH.
        if let Ok(path) = env::join_paths(path.chain(home.map(|home| home.join("bin")))) {
            self.0.insert("PATH".into(), path);
        }
        self
    }
}
