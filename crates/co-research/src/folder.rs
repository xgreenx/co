//! The folder of a research.

use std::{
    fs,
    io::{
        self,
        ErrorKind,
    },
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    CompanyRoles,
    IfThere as _,
    Refuses,
    Replace as _,
    Uncopied,
};
use thiserror::Error;
use toml::de::Error as TomlError;

use crate::{
    Broken,
    Lacks,
    Name,
    NoRound,
    Part,
    Past,
    Plan,
    Round,
    Seal,
    plan::Written,
};

/// What a new research holds: each file by its path, the texts empty.
const FILES: [(&str, &str); 7] = [
    (Research::FILE, include_str!("new.toml")),
    ("asks/new-way.md", ""),
    ("cases/better-known/goals.md", ""),
    ("cases/better-known/accepted.md", ""),
    ("cases/better-known/key.md", ""),
    ("cases/right-as-it-is/goals.md", ""),
    ("cases/right-as-it-is/accepted.md", ""),
];
/// The file of the seal.
const SEAL: &str = "sealed.json";
/// The folders for the code of a new research's cases.
const CODE: [&str; 2] = ["cases/better-known/code", "cases/right-as-it-is/code"];

/// Why a research can't go on.
#[derive(Debug, Error)]
pub enum ResearchError {
    /// A new one has the name of another.
    #[error("{} stands already", .0.display())]
    Exists(PathBuf),
    /// Nobody made it.
    #[error("there is no {}: `co research new <name>` makes one", .0.display())]
    Unknown(PathBuf),
    /// A file or folder did not read.
    #[error("{}: {source}", path.display())]
    Unread {
        /// The file or folder.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// Another run holds it.
    #[error("a round of {} runs already: wait for its table", .0.display())]
    Running(PathBuf),
    /// The round may not start.
    #[error(transparent)]
    NoRound(#[from] NoRound),
    /// What the answers are held against changed after they came.
    #[error(transparent)]
    Broken(#[from] Broken),
    /// `research.toml` holds something else.
    #[error("{}: {source}", file.display())]
    Toml {
        /// The file.
        file: PathBuf,
        /// Why.
        source: Box<TomlError>,
    },
    /// The plan lacks something, so no round starts.
    #[error("{} is not ready. It lacks:{lacks}", file.display())]
    NotReady {
        /// The file.
        file: PathBuf,
        /// What it lacks.
        lacks: Lacks,
    },
}

impl Refuses for ResearchError {}

impl ResearchError {
    /// `path` did not read, or was not written.
    pub(crate) fn unread(path: &Path) -> impl FnOnce(io::Error) -> ResearchError {
        let path = path.to_owned();
        |source| ResearchError::Unread { path, source }
    }
}

impl From<Uncopied> for ResearchError {
    fn from(Uncopied { path, source }: Uncopied) -> ResearchError {
        ResearchError::Unread { path, source }
    }
}

/// The folder of one research: its plan, and the texts and the code that the plan names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Research(PathBuf);

impl Research {
    /// The file of its plan.
    pub const FILE: &str = "research.toml";

    /// The one called `name` in the folder `researches`.
    pub fn at(researches: &Path, name: &Name) -> Research {
        Research(researches.join(name.as_str()))
    }

    /// Its folder.
    pub fn folder(&self) -> &Path {
        &self.0
    }

    /// Makes it, with a plan that names every text still to write; refused where one of its name stands.
    pub fn create(&self) -> Result<(), ResearchError> {
        let folder = self.folder();
        if let Some(researches) = folder.parent() {
            fs::create_dir_all(researches).map_err(ResearchError::unread(researches))?;
        }
        fs::create_dir(folder).map_err(|source| match source.kind() {
            ErrorKind::AlreadyExists => ResearchError::Exists(folder.to_owned()),
            _ => ResearchError::unread(folder)(source),
        })?;
        for code in CODE {
            let code = folder.join(code);
            fs::create_dir_all(&code).map_err(ResearchError::unread(&code))?;
        }
        for (file, text) in FILES {
            let file = folder.join(file);
            if let Some(beside) = file.parent() {
                fs::create_dir_all(beside).map_err(ResearchError::unread(beside))?;
            }
            fs::write(&file, text).map_err(ResearchError::unread(&file))?;
        }
        Ok(())
    }

    /// Its plan, for a company that has `roles`; refused with all that it lacks.
    pub fn plan(&self, roles: &CompanyRoles) -> Result<Plan, ResearchError> {
        let file = self.folder().join(Research::FILE);
        let text = fs::read_to_string(&file).if_there();
        let text = text
            .map_err(ResearchError::unread(&file))?
            .ok_or_else(|| ResearchError::Unknown(file.clone()))?;
        let written: Written =
            toml::from_str(&text).map_err(|source| ResearchError::Toml {
                file,
                source: Box::new(source),
            })?;
        let plan = written.checked(self.folder(), roles)?;
        self.seal()?.over(&plan, [])?;
        Ok(plan)
    }

    /// The round of `part` of `plan` after those of `past`, which may start now: the bar and what its cases are held
    /// against are sealed, and [`Research::plan`] refuses a change of them from here on.
    pub fn begin<'p>(
        &self,
        plan: &'p Plan,
        part: &Part,
        past: &Past,
    ) -> Result<Round<'p>, ResearchError> {
        let round = plan.round(part, past)?;
        let cases = round.pairs().iter().map(|ask| ask.case);
        let seal = self.seal()?.over(plan, cases)?;
        let file = self.folder().join(SEAL);
        let unwritten = ResearchError::unread(&file);
        let text = serde_json::to_vec_pretty(&seal).map_err(io::Error::from);
        text.and_then(|text| file.replace_synced(&text))
            .map_err(unwritten)?;
        Ok(round)
    }

    /// What is sealed; nothing before the first round.
    fn seal(&self) -> Result<Seal, ResearchError> {
        let file = self.folder().join(SEAL);
        let text = fs::read(&file).if_there();
        let Some(text) = text.map_err(ResearchError::unread(&file))? else {
            return Ok(Seal::default());
        };
        serde_json::from_slice(&text)
            .map_err(|error| ResearchError::unread(&file)(error.into()))
    }
}
