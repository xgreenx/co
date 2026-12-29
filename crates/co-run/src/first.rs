//! The programs of a run on this machine: the daemon's copies of cargo and forge stand first on its PATH where the lock
//! closes the folder of the originals to the run's member and may refuse them to all that the run starts.

use std::{
    env,
    ffi::OsStr,
    io,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    time::Duration,
};

use co_core::{
    CommandRunner as _,
    Env,
    Refusal,
    RunError,
    System,
};

use crate::{
    entry::What,
    folders::ProgramFolders,
    kept::{
        CARGO,
        FORGE,
        Kept,
        KeptPrograms,
    },
    pinned::Pinned,
};

/// The variable by which rustup's programs, and all that a run starts, take one toolchain in every folder.
pub(crate) const TOOLCHAIN: &str = "RUSTUP_TOOLCHAIN";

/// The daemon's copies, and what has the daemon lay one.
pub struct Programs<'a> {
    /// The copies and their originals.
    pub kept: KeptPrograms,
    /// Asks the daemon for a copy that does not stand: where it lies.
    pub lays: &'a dyn Fn(&Kept) -> Result<PathBuf, Refusal>,
    /// The CARGO_HOME of a run that the lock keeps from writing the shared one; none where it takes its caller's. A run of
    /// a commit has its own.
    pub cargo_home: Option<PathBuf>,
    /// The folders of programs that the lock closes to the run's member. The copy of a program comes before an original in
    /// one of these alone.
    pub closed: Vec<PathBuf>,
}

impl Programs<'_> {
    /// Takes the toolchain out of `words`, those of `cargo +<toolchain> …`: only rustup's cargo reads such a word, never the
    /// copy. None where the words name none, or where `env` leads in `folder` to a cargo that no copy stands before.
    pub(crate) fn named_in(
        &self,
        words: &mut Vec<String>,
        env: &Env,
        folder: &Path,
    ) -> Option<String> {
        let [program, word, ..] = words.as_slice() else {
            return None;
        };
        let named = word.strip_prefix('+').filter(|_| program == CARGO)?;
        let named = named.to_owned();
        self.closed_rustup(env, folder)?;
        words.remove(1);
        Some(named)
    }

    /// Rustup, where `env` leads in `folder` to its cargo and the lock closes that one.
    fn closed_rustup(&self, env: &Env, folder: &Path) -> Option<PathBuf> {
        let rustup = self.kept.rustup()?;
        (self.closes(rustup.parent()) && env.leads(CARGO, folder, rustup.parent()))
            .then_some(rustup)
    }

    fn closes(&self, folder: Option<&Path>) -> bool {
        folder.is_some_and(|folder| self.closed.iter().any(|closed| closed == folder))
    }

    /// The copy of `program`: the one that stands where its original is unchanged, else the one the daemon lays on this
    /// ask.
    pub fn copy(&self, program: &Kept) -> Result<PathBuf, Refusal> {
        match self.kept.ready(program)? {
            Some(copy) => Ok(copy),
            None => (self.lays)(program),
        }
    }

    /// The folders of programs that the settings name.
    pub(crate) fn folders(&self) -> &ProgramFolders {
        &self.kept.folders
    }

    /// Puts the copies first on the PATH of `command`, where that PATH leads to rustup's cargo or to Foundry's forge and
    /// the lock closes these: the cargo of the toolchain that its variable names, else the files that were queued for
    /// `script`, the run that a repository's script starts and whose files it lays elsewhere, else rustup in its folder. This
    /// toolchain's programs stand behind it. A program without a copy starts as it did; the lines say why it has none.
    pub(crate) fn come_first(
        &self,
        command: &mut Command,
        script: Option<&What>,
    ) -> Vec<String> {
        let env = command.env_given();
        let folder = command.get_current_dir().unwrap_or(Path::new("."));
        let named = env.0.get(OsStr::new(TOOLCHAIN));
        let named = named.and_then(|named| named.to_str());
        let named = named.filter(|named| !named.is_empty());

        let (mut first, mut behind, mut said) = (Vec::new(), None, Vec::new());
        let mut toolchain = None;
        if let Some(rustup) = self.closed_rustup(&env, folder) {
            match self.cargo(&rustup, folder, named, script) {
                Ok(cargo) => {
                    first.extend(cargo.copy.parent().map(Path::to_owned));
                    behind = Some(cargo.programs);
                    toolchain = Some(cargo.toolchain);
                }
                Err(why) => said.push(without(CARGO, &why)),
            }
        }
        if let Some(foundry) = self.folders().holding(FORGE, &self.kept.home).next()
            && self.closes(Some(&foundry))
            && env.leads(FORGE, folder, Some(&foundry))
        {
            match self.copy(&Kept::Forge) {
                Ok(copy) => first.extend(copy.parent().map(Path::to_owned)),
                Err(why) => said.push(without(FORGE, &why)),
            }
        }
        if first.is_empty() {
            return said;
        }
        let path = env.0.get(OsStr::new("PATH")).into_iter();
        let path = path.flat_map(env::split_paths);
        match env::join_paths(first.into_iter().chain(behind).chain(path)) {
            Ok(path) => {
                command.env("PATH", path);
                if let Some(toolchain) = toolchain {
                    command.env(TOOLCHAIN, toolchain);
                }
            }
            Err(error) => said.push(format!("no copy of the daemon's starts: {error}")),
        }
        said
    }

    /// The copy of the cargo for the toolchain `named`, else for that of the files of `script`, else for the one that
    /// `rustup` names in `folder`.
    fn cargo(
        &self,
        rustup: &Path,
        folder: &Path,
        named: Option<&str>,
        script: Option<&What>,
    ) -> Result<Cargo, Refusal> {
        let pinned = match script.filter(|_| named.is_none()) {
            Some(what) => what.pinned()?,
            None => None,
        };
        let named = named.or(pinned.as_ref().map(Pinned::channel));
        let toolchain = self.kept.toolchain(rustup, folder, named)?;
        Ok(Cargo {
            copy: self.copy(&Kept::Cargo(toolchain.clone()))?,
            programs: self.kept.programs(&toolchain)?,
            toolchain: toolchain.into(),
        })
    }
}

/// The copy of a toolchain's cargo.
struct Cargo {
    copy: PathBuf,
    /// The folder of the toolchain's own programs.
    programs: PathBuf,
    toolchain: String,
}

/// The variables of a command.
trait Given {
    /// Those that it is given by itself, without what it takes from this program.
    fn env_given(&self) -> Env;
}

impl Given for Command {
    fn env_given(&self) -> Env {
        let given = self.get_envs();
        Env(given
            .filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())))
            .collect())
    }
}

/// The variable that names the oldest macOS a program is to run on. A C build script asks Xcode where it is not set, which
/// takes minutes on a busy machine.
const OLDEST: &str = "MACOSX_DEPLOYMENT_TARGET";
/// How long the rustc of a run may take to answer. It may be a program of the commit, and holds the lane meanwhile.
const ANSWERS: Duration = Duration::from_secs(10);
/// The most bytes that are read of its answer.
const LONGEST_ANSWER: u64 = 64 * 1024;

/// A command that may build for macOS.
pub(crate) trait ForMacos {
    /// Names the oldest macOS to its C build scripts, where it does not yet: the one that the rustc of its own PATH builds for.
    /// The line says why it stays unnamed. A PATH without a rustc needs none.
    fn for_the_oldest_macos(&mut self) -> Option<String>;
}

impl ForMacos for Command {
    fn for_the_oldest_macos(&mut self) -> Option<String> {
        let mut env = self.env_given();
        if !cfg!(target_os = "macos") || env.0.contains_key(OsStr::new(OLDEST)) {
            return None;
        }
        // A toolchain that is not there is the run's own to fetch, whose log shows it.
        env.0.insert("RUSTUP_AUTO_INSTALL".into(), "0".into());
        let asks = ["rustc", "--print", "deployment-target"].map(str::to_owned);
        let asks = co_core::Command::new(asks, ANSWERS)
            .env(env)
            .cwd(self.get_current_dir().unwrap_or(Path::new(".")))
            .guest(LONGEST_ANSWER);
        let unnamed = |why: &str| Some(format!("{OLDEST} stays unset: {why}"));
        let said = match System::default().run(&asks) {
            Ok(said) => said,
            Err(RunError::Spawn { source, .. })
                if source.kind() == io::ErrorKind::NotFound =>
            {
                return None;
            }
            Err(error) => return unnamed(&error.to_string()),
        };
        // Its answer is the variable and its value.
        let answer = String::from_utf8_lossy(&said.stdout);
        match answer.trim().split_once('=') {
            Some((_, oldest)) if said.succeeded() => {
                self.env(OLDEST, oldest);
                None
            }
            _ => unnamed(&said.said()),
        }
    }
}

/// The line of a run's log for a `program` that has no copy.
fn without(program: &str, why: &Refusal) -> String {
    format!("{program} starts without the daemon's copy: {why}")
}

/// Where a PATH leads.
trait Leads {
    /// Whether its first `program`, looked for from `cwd`, lies in `folder`.
    fn leads(&self, program: &str, cwd: &Path, folder: Option<&Path>) -> bool;
}

impl Leads for Env {
    fn leads(&self, program: &str, cwd: &Path, folder: Option<&Path>) -> bool {
        let found = self.which_real(program, cwd);
        let real = |folder: &Path| folder.canonicalize().ok();
        let found = found.as_deref().and_then(Path::parent).and_then(real);
        found.is_some() && found == folder.and_then(real)
    }
}
