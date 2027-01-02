//! What makes the index of a commit, one for each language.

use crate::{
    Build,
    BuildError,
    CompileError,
    Files,
    Index,
    STOP,
    Why,
    build::RULES,
    contracts::Contracts,
    loaded,
    missing::{
        Language,
        Missing,
    },
    remarks::Remarks,
    script::is_script,
    typescript::TypeScript,
    workspaces::{
        NoWorkspace,
        Workspaces,
    },
};
use co_core::{
    CommandRunner,
    Refuses,
    RunError,
    Sha,
    SolidityPath as _,
};
use std::{
    fs,
    mem,
    path::{
        Path,
        PathBuf,
    },
};

/// Why a commit gives no index, or none of one language. Each holds a sentence without its full stop.
#[derive(Clone, Debug, thiserror::Error)]
pub enum NoPart {
    /// The commit itself gives none, whenever it is tried.
    #[error("{0}")]
    InCommit(String),
    /// It needs a folder that the commit's own `.gitignore` keeps out of it: nobody's fault, whenever it is tried.
    #[error("{0}")]
    Ignored(String),
    /// A program that this machine has not would read it.
    #[error("{why}")]
    NotInstalled {
        /// Which, in a sentence without its full stop.
        why: String,
        /// The paths of which one holds it once it is installed; nothing stands there.
        absent: Vec<PathBuf>,
    },
    /// This machine reaches no other one now.
    #[error("{0}")]
    NoNetwork(String),
    /// Something else stood in the way, and another try may give it.
    #[error("{0}")]
    ForNow(String),
}

impl NoPart {
    /// Whether the same commit may be read at another time.
    pub(crate) fn may_pass(&self) -> bool {
        !matches!(self, NoPart::InCommit(_) | NoPart::Ignored(_))
    }
}

impl Refuses for NoPart {}

/// A place where a program may come to stand.
pub(crate) trait Taken {
    /// Whether anything stands there, a link that leads nowhere too.
    fn is_taken(&self) -> bool;
}

impl Taken for Path {
    fn is_taken(&self) -> bool {
        fs::symlink_metadata(self).is_ok()
    }
}

impl From<RunError> for NoPart {
    fn from(error: RunError) -> NoPart {
        match error {
            RunError::TooMuch { .. } | RunError::PastBound(_) => {
                NoPart::InCommit(error.to_string())
            }
            _ => NoPart::ForNow(error.to_string()),
        }
    }
}

impl From<BuildError> for NoPart {
    fn from(error: BuildError) -> NoPart {
        match error {
            BuildError::Git(refused) => refused.into(),
            error => NoPart::InCommit(error.to_string()),
        }
    }
}

/// The files that hold no code, and by which another part of it may compile: the settings of a build and the versions of
/// what it takes.
const SETTINGS: [&str; 4] = [".toml", ".lock", ".json", ".yaml"];

/// Reads the code of one language.
pub trait Reader {
    /// Whether `paths`, those of a commit, hold code that it reads.
    fn reads(&self, paths: &[String]) -> bool;

    /// The index of `at`, or why there is none.
    fn index(&self, at: &Files<'_>) -> Result<Index, NoPart>;
}

impl Build<'_> {
    /// Whether `paths`, those of a commit, hold a package of Rust.
    pub(crate) fn is_among(paths: &[String]) -> bool {
        paths
            .iter()
            .any(|path| path.rsplit('/').next() == Some("Cargo.toml"))
    }
}

impl Reader for Build<'_> {
    fn reads(&self, paths: &[String]) -> bool {
        Build::is_among(paths)
    }

    fn index(&self, at: &Files<'_>) -> Result<Index, NoPart> {
        self.index(at.commit, at.runner).map_err(|error| {
            let why = error.sentence();
            match error {
                error if error.is_away() => NoPart::NoNetwork(why),
                CompileError::Submodules(why) => why,
                error if self.whose.is_others() || error.lies_in_commit() => {
                    NoPart::InCommit(why)
                }
                _ => NoPart::ForNow(why),
            }
        })
    }
}

/// The readers that a commit is given to, each for its own language.
pub struct Readers<'r> {
    rust: Build<'r>,
    scripts: TypeScript<'r>,
    contracts: Contracts<'r>,
}

impl<'r> Readers<'r> {
    /// All there are, by the clone, the folder and the bounds of `rust`, which reads Rust. Below the folder `home` stand the
    /// compilers of contracts.
    pub fn of(rust: Build<'r>, home: &'r Path) -> Readers<'r> {
        let scripts = TypeScript {
            folder: rust.folder,
            place: rust.typescript,
            whose: rust.whose,
        };
        let contracts = Contracts {
            folder: rust.folder,
            whose: rust.whose,
            home,
        };
        Readers {
            rust,
            scripts,
            contracts,
        }
    }

    /// Whether somebody has the build in the folder stop.
    fn is_stopped(&self) -> bool {
        self.rust.folder.with_extension(STOP).exists()
    }

    /// Why no reader finds anything to read at `commit` of the repository at `clone`; none where one does. Where git gives no
    /// answer, the reading itself says why.
    pub fn nothing_at(
        clone: &Path,
        commit: &Sha,
        runner: &dyn CommandRunner,
    ) -> Option<Why> {
        let at = Files {
            clone,
            commit,
            runner,
        };
        let paths = at.paths().ok()?;
        if TypeScript::is_among(&paths) || Contracts::is_among(&paths) {
            return None;
        }
        match Workspaces::among(&paths) {
            Ok(_) | Err(NoWorkspace::Run(_)) => None,
            Err(NoWorkspace::NoRust) => Some(Why::NoCode),
        }
    }

    /// Whether one of the files that differ between the commits `from` and `to` of the repository at `clone` is read here as
    /// text: code, or what tells where code is started. The settings of a build and the versions of what it takes are none.
    /// Where the index of `from` `lacks` a part, those count too.
    pub fn any_reads(
        clone: &Path,
        (from, to): (&Sha, &Sha),
        lacks: bool,
        runner: &dyn CommandRunner,
    ) -> Result<bool, RunError> {
        let to = Files {
            clone,
            commit: to,
            runner,
        };
        let reads = |path: &String| {
            path.ends_with(".rs")
                || path == RULES
                || is_script(path)
                || path.is_solidity()
                || loaded::tells(path)
                || lacks && SETTINGS.iter().any(|ending| path.ends_with(ending))
        };
        Ok(to.differing(from)?.iter().any(reads))
    }

    /// The index of `commit` with the part of each language that it holds. A part that is not read is told as missing beside
    /// the others, with why. Only a stop refuses the whole.
    pub fn index(
        &self,
        commit: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<Index, NoPart> {
        let at = Files {
            clone: self.rust.clone,
            commit,
            runner,
        };
        let paths = at.paths()?;
        let each: [(Language, &dyn Reader); 3] = [
            (Language::Rust, &self.rust),
            (Language::Scripts, &self.scripts),
            (Language::Solidity, &self.contracts),
        ];
        let mut whole: Option<Index> = None;
        let mut missing = Vec::new();
        for (language, reader) in each {
            if !reader.reads(&paths) {
                continue;
            }
            match reader.index(&at) {
                // What the stop cut off is no fault of the commit, and a part may lack it.
                _ if self.is_stopped() => {
                    return Err(NoPart::ForNow("it was stopped".to_owned()));
                }
                Ok(part) => match &mut whole {
                    Some(whole) => whole.join(part),
                    None => whole = Some(part),
                },
                Err(why) => missing.push((language, why)),
            }
        }
        let Some(mut whole) = whole else {
            return Err(NoPart::of(missing.into_iter().map(|(_, why)| why)));
        };
        for (language, why) in missing {
            if let (Language::Rust, NoPart::InCommit(why)) = (language, &why)
                && !self.rust.whose.is_others()
            {
                whole.remarks = Some(Remarks::nothing_read(why.clone()));
            }
            whole.leave_out(Missing::Language(language).to_string(), why);
        }
        Ok(match self.rust.whose.is_others() {
            true => whole.cut(),
            false => whole,
        })
    }
}

impl NoPart {
    /// That a program is not installed, and `why`: one of `places` would hold it. Only those where nothing stands are kept,
    /// since what stands there already is not what is wanted.
    pub(crate) fn not_installed(
        why: String,
        places: impl IntoIterator<Item = PathBuf>,
    ) -> NoPart {
        let absent = places.into_iter().filter(|place| !place.is_taken());
        NoPart::NotInstalled {
            why,
            absent: absent.collect(),
        }
    }

    /// Why there is no index at all, where each part is `missing`: by a cause that may pass, where one of them is.
    pub(crate) fn of(missing: impl Iterator<Item = NoPart>) -> NoPart {
        let mut missing: Vec<NoPart> = missing.collect();
        let mut why: Vec<String> = missing.iter().map(NoPart::to_string).collect();
        why.dedup();
        let why = why.join("; ");
        if missing.is_empty() {
            return NoPart::InCommit(Why::NoCode.to_string());
        }
        let is_any = |is: fn(&NoPart) -> bool| missing.iter().any(is);
        if is_any(|why| matches!(why, NoPart::ForNow(_))) {
            NoPart::ForNow(why)
        } else if is_any(|why| matches!(why, NoPart::NoNetwork(_))) {
            NoPart::NoNetwork(why)
        } else if is_any(|why| matches!(why, NoPart::NotInstalled { .. })) {
            let absent = missing.iter_mut().filter_map(|why| match why {
                NoPart::NotInstalled { absent, .. } => Some(mem::take(absent)),
                _ => None,
            });
            let absent = absent.flatten().collect();
            NoPart::NotInstalled { why, absent }
        } else {
            NoPart::InCommit(why)
        }
    }
}
