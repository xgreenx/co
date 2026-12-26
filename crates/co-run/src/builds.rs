//! The stand-ins of cargo and forge on a member's PATH, which co passes for the builds it starts.

use std::env;
use std::ffi::OsStr;
use std::path::PathBuf;

use co_core::{Env, Program as _};

/// The programs whose company shim stands in a folder of its own.
const BUILDS: [&str; 2] = ["cargo", "forge"];

/// An environment for a build co starts.
pub trait PastBuilds {
    /// This environment with PATH past the folders of the shims of cargo and forge; the shims of gh and git stay.
    fn without_builds(self) -> Env;
}

impl PastBuilds for Env {
    fn without_builds(mut self) -> Env {
        if let Some(path) = self.0.get(OsStr::new("PATH")) {
            let dirs = env::split_paths(path).filter(|d| !BUILDS.iter().any(|t| d.join(t).is_shim()));
            if let Ok(path) = env::join_paths(dirs.collect::<Vec<PathBuf>>()) {
                self.0.insert("PATH".into(), path);
            }
        }
        self
    }
}
