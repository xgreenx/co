//! What PATH holds for a build that co starts: the real cargo and forge, past the stand-ins of a member's session.

use std::{
    env,
    ffi::OsStr,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Env,
    Program as _,
};

/// The programs whose company shim stands in a folder of its own.
const BUILDS: [&str; 3] = ["cargo", "forge", "docker"];

/// The folders where rustup and Foundry put their programs, below the home. A session's PATH holds neither.
pub const PROGRAMS: [&str; 2] = [".cargo/bin", ".foundry/bin"];

/// An environment for a build or a container co starts.
pub trait PastBuilds {
    /// This environment with PATH past the folders of the shims of cargo, forge and docker; the shims of gh and git stay.
    fn without_builds(self) -> Env;

    /// This environment with the folders of rustup's and Foundry's programs behind the others on PATH, whoever set it: a
    /// member's session and a launchd job have neither there.
    fn with_programs(self) -> Env;

    /// This environment with `bin`, the programs of a compiler, before the others on PATH, the folder of Foundry's behind
    /// them, and rustup's nowhere there.
    fn with_compiler(self, bin: &Path) -> Env;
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

    fn with_programs(mut self) -> Env {
        let named = |name: &str| {
            let value = self.0.get(OsStr::new(name));
            value.filter(|value| !value.is_empty())
        };
        let cargo = named("CARGO_HOME").map(|home| Path::new(home).join("bin"));
        let home = named("HOME").map(Path::new);
        let programs = home
            .into_iter()
            .flat_map(|home| PROGRAMS.map(|below| home.join(below)));
        let path = named("PATH").into_iter().flat_map(env::split_paths);
        // A folder with a `:` in its name can't stand on PATH.
        if let Ok(path) = env::join_paths(path.chain(cargo).chain(programs)) {
            self.0.insert("PATH".into(), path);
        }
        self
    }

    fn with_compiler(mut self, bin: &Path) -> Env {
        let named = |name: &str| {
            let value = self.0.get(OsStr::new(name));
            value.filter(|value| !value.is_empty()).map(Path::new)
        };
        let [cargo, foundry] =
            PROGRAMS.map(|below| named("HOME").map(|home| home.join(below)));
        let rustups = [cargo, named("CARGO_HOME").map(|home| home.join("bin"))];
        let path = self.0.get(OsStr::new("PATH")).into_iter();
        let path = path
            .flat_map(env::split_paths)
            .filter(|dir| !rustups.iter().flatten().any(|rustup| rustup == dir));
        // A folder with a `:` in its name can't stand on PATH.
        if let Ok(path) =
            env::join_paths([bin.to_owned()].into_iter().chain(path).chain(foundry))
        {
            self.0.insert("PATH".into(), path);
        }
        self
    }
}
