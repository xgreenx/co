//! What PATH holds for a build that co starts: the real cargo and forge, past the stand-ins of a member's session.

use std::{
    env::{
        self,
        JoinPathsError,
    },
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

/// The folders of macOS's own programs.
const SYSTEM: [&str; 4] = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"];

/// Where Xcode's folder of developer tools holds its compilers. Apple's smaller package has them in its `usr/bin`.
const COMPILERS: &str = "Toolchains/XcodeDefault.xctoolchain/usr/bin";

/// Where a folder of developer tools holds what programs for macOS are built against: Xcode's, and the smaller package's.
const SDKS: [&str; 2] = [
    "Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk",
    "SDKs/MacOSX.sdk",
];

/// What a run of a commit gets of its caller's variables, a name of a kind by its start with the `_`. None of them names a
/// program, or a folder or settings of one.
const PLAIN: [&str; 6] = ["USER", "LOGNAME", "LANG", "LC_", "TERM", "TZ"];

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

    /// The environment of a run of a commit in `home`: of this one the plain variables alone, and `folders`, Apple's compilers
    /// and the folders of macOS on PATH.
    fn of_commit(self, home: &Path, folders: &[PathBuf]) -> Result<Env, JoinPathsError>;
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

    fn of_commit(
        mut self,
        home: &Path,
        folders: &[PathBuf],
    ) -> Result<Env, JoinPathsError> {
        self.0.retain(|name, _| name.is_among(&PLAIN));
        self.0.insert("HOME".into(), home.into());
        let developer = Env::developer_folder();
        let compilers = Some(developer.join(COMPILERS)).filter(|folder| folder.is_dir());
        let folders = folders.iter().chain(&compilers).map(PathBuf::as_path);
        let path = env::join_paths(folders.chain(SYSTEM.map(Path::new)))?;
        self.0.insert("PATH".into(), path);
        // With both, a run starts the tools of the developer folder itself.
        let sdk = SDKS.map(|below| developer.join(below));
        if let Some(sdk) = sdk.into_iter().find(|sdk| sdk.is_dir()) {
            self.0.insert("SDKROOT".into(), sdk.into());
        }
        self.0.insert("xcrun_nocache".into(), "1".into());
        Ok(self)
    }
}

/// The name of a variable.
pub(crate) trait VariableName {
    /// Whether it is one of `names`, or of a kind that one of them names by its start with the `_`.
    fn is_among(&self, names: &[&str]) -> bool;
}

impl VariableName for OsStr {
    fn is_among(&self, names: &[&str]) -> bool {
        self.to_str().is_some_and(|name| {
            let is =
                |one: &&str| name == *one || one.ends_with('_') && name.starts_with(one);
            names.iter().any(is)
        })
    }
}
