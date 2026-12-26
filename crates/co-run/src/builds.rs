//! The stand-ins of cargo, forge and docker on a member's PATH, which co passes for what it starts of them.

use std::{
    env,
    ffi::OsStr,
    path::PathBuf,
};

use co_core::{
    Env,
    Program as _,
};

/// The programs whose company shim stands in a folder of its own.
const BUILDS: [&str; 3] = ["cargo", "forge", "docker"];

/// An environment for a build or a container co starts.
pub trait PastBuilds {
    /// This environment with PATH past the folders of the shims of cargo, forge and docker; the shims of gh and git stay.
    fn without_builds(self) -> Env;
}

impl PastBuilds for Env {
    fn without_builds(mut self) -> Env {
        if let Some(path) = self.0.get(OsStr::new("PATH")) {
            let dirs = env::split_paths(path)
                .filter(|d| !BUILDS.iter().any(|t| d.join(t).is_shim()));
            if let Ok(path) = env::join_paths(dirs.collect::<Vec<PathBuf>>()) {
                self.0.insert("PATH".into(), path);
            }
        }
        self
    }
}
