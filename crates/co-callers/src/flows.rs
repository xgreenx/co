//! The code of a commit's functions, for the checks of it: a file for each crate, called by what it holds, which the
//! commit's index names.

use crate::index::Cut as _;
use co_core::Replace as _;
use co_facts::{
    Facts,
    flow::{
        CrateFacts,
        ENDING,
        FORM,
        Flow,
        MOST,
        NoFacts,
        digest,
    },
};
use co_sys::OwnFolder as _;
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};
use std::{
    fmt::{
        self,
        Display,
        Formatter,
    },
    fs::File,
    io::{
        self,
        Read as _,
    },
    path::{
        Path,
        PathBuf,
    },
    str::FromStr,
};

/// The folder below a build's own in which it lays the files until a shelf takes them. What is compiled cannot write there.
const STAGED: &str = "flows";

/// The code of each crate of a commit.
pub(crate) type Flows = Vec<CrateFlow>;

/// The code of one crate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CrateFlow {
    /// The crate's name, as code writes it.
    pub(crate) name: String,
    /// Its package.
    pub(crate) package: String,
    /// Its first file.
    pub(crate) root: String,
    /// Whether it was compiled with its tests.
    pub(crate) with_tests: bool,
    /// Where its code lies.
    pub(crate) code: CodeIn,
}

/// Where a crate's code lies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum CodeIn {
    /// In this file of a shelf's room.
    File(FlowName),
    /// In none, and why.
    None(String),
}

/// The name of a file by a digest of its bytes and the number of its form.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(crate) struct FlowName(String);

/// A text that names no such file.
#[derive(Debug, thiserror::Error)]
#[error("`{0}` names no file of a crate's code")]
pub(crate) struct NoFlowName(String);

impl FlowName {
    fn of(bytes: &[u8]) -> FlowName {
        let digest = hex::encode(Sha256::digest(bytes));
        FlowName(format!("{digest}.{ENDING}-{FORM}"))
    }
}

impl FromStr for FlowName {
    type Err = NoFlowName;

    /// Of any form: whoever lets files go knows those of other versions too.
    fn from_str(text: &str) -> Result<FlowName, NoFlowName> {
        let parts = text.split_once('.').and_then(|(digest, ending)| {
            let form = ending.strip_prefix(ENDING)?.strip_prefix('-')?;
            Some((digest, form.parse::<u32>().ok()?))
        });
        let is_one = parts.is_some_and(|(digest, _)| {
            digest.len() == 64 && digest.bytes().all(|one| one.is_ascii_hexdigit())
        });
        match is_one {
            true => Ok(FlowName(text.to_owned())),
            false => Err(NoFlowName(text.to_owned())),
        }
    }
}

impl TryFrom<String> for FlowName {
    type Error = NoFlowName;

    fn try_from(text: String) -> Result<FlowName, NoFlowName> {
        text.parse()
    }
}

impl From<FlowName> for String {
    fn from(name: FlowName) -> String {
        name.0
    }
}

impl Display for FlowName {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The folder in which a build lays its crates' code.
pub(crate) struct Staging {
    folder: PathBuf,
    /// How many bytes may still be laid.
    room: u64,
}

impl Staging {
    /// That of the build in `folder`, without what an earlier one left, for files of `room` bytes.
    pub(crate) fn fresh(folder: &Path, room: u64) -> io::Result<Staging> {
        let folder = folder.join(STAGED);
        folder.remove_own()?;
        folder.make_own()?;
        Ok(Staging { folder, room })
    }

    pub(crate) fn into_folder(self) -> PathBuf {
        self.folder
    }

    /// Lays the code of the crate of these `facts`, whose clippy wrote it to `file`, and tells where it lies. Code of other
    /// people ran beside that clippy, so nothing of it counts before all of it was looked at.
    pub(crate) fn lay(&mut self, facts: &Facts, file: Option<File>) -> CodeIn {
        let told = match &facts.flow {
            Some(Flow::Written(told)) => *told,
            Some(Flow::Not(why)) => {
                let mut why = why.clone();
                why.cut_says();
                return CodeIn::None(why);
            }
            None => return CodeIn::None("its build wrote none".to_owned()),
        };
        self.laid(told, file)
            .unwrap_or_else(|why| CodeIn::None(why.to_string()))
    }

    fn laid(&mut self, told: u64, file: Option<File>) -> Result<CodeIn, NotLaid> {
        let file = file.ok_or(NotLaid::Gone)?;
        let most = MOST.min(self.room);
        // Before a byte of it is read.
        if file.metadata()?.len() > most {
            return Err(NotLaid::TooMuch(most >> 20));
        }
        let mut bytes = Vec::new();
        file.take(most + 1).read_to_end(&mut bytes)?;
        let size = bytes.len() as u64;
        if size > most {
            return Err(NotLaid::TooMuch(most >> 20));
        }
        if digest(&bytes) != told {
            return Err(NotLaid::Another);
        }
        CrateFacts::checked(&bytes).map_err(NotLaid::Bad)?;
        let name = FlowName::of(&bytes);
        let path = self.folder.join(&name.0);
        if !path.try_exists()? {
            path.replace_synced(&bytes)?;
            self.room -= size;
        }
        Ok(CodeIn::File(name))
    }
}

/// Why the file of a crate's code is not laid.
#[derive(Debug, thiserror::Error)]
enum NotLaid {
    #[error("its file is gone")]
    Gone,
    #[error("its file is that of another build")]
    Another,
    #[error("its file takes more than the {0} MB that are left for it")]
    TooMuch(u64),
    #[error("its file is not read: {0}")]
    Bad(NoFacts),
    #[error("its file is not kept: {0}")]
    File(#[from] io::Error),
}
