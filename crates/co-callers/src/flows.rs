//! The code of a commit's functions, for the checks of it: a file for each crate, called by what it holds, which the
//! commit's index names.

use crate::{
    Index,
    index::Cut as _,
};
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
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt::{
        self,
        Display,
        Formatter,
    },
    fs::{
        self,
        File,
    },
    io::{
        self,
        ErrorKind,
        Read as _,
    },
    panic,
    path::{
        Path,
        PathBuf,
    },
    str::FromStr,
    sync::Arc,
    thread,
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

/// Where the code of a commit's functions lies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeFiles {
    /// The folder of their files.
    room: PathBuf,
    flows: Flows,
}

impl CodeFiles {
    /// That of `flows`, whose files lie in `room`.
    pub(crate) fn of(flows: Flows, room: &Path) -> CodeFiles {
        CodeFiles {
            room: room.to_owned(),
            flows,
        }
    }

    /// The code. A crate whose file went meanwhile is among the missing ones.
    pub fn read(self) -> CommitCode {
        CommitCode::read(self.flows, &self.room)
    }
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
    /// That of the file of these bytes, in the form of this version.
    pub(crate) fn of(bytes: &[u8]) -> FlowName {
        let digest = hex::encode(Sha256::digest(bytes));
        FlowName(format!("{digest}.{ENDING}-{FORM}"))
    }

    /// Whether this version reads its form.
    pub(crate) fn is_read_here(&self) -> bool {
        let form = self.0.rsplit_once('-').map(|(_, form)| form);
        form.and_then(|form| form.parse().ok()) == Some(FORM)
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

/// The code of the functions of a commit's crates.
#[derive(Debug)]
pub struct CommitCode {
    /// What the compiler said of each crate whose code is there.
    pub crates: Vec<CrateFacts>,
    /// The crates whose code is not.
    pub missing: Vec<NoCode>,
}

/// A crate whose code is not there.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NoCode {
    /// Its first file.
    pub root: String,
    /// Why.
    pub why: String,
}

impl CommitCode {
    /// That of `flows`, whose files lie in `room`.
    pub(crate) fn read(flows: Flows, room: &Path) -> CommitCode {
        let read = thread::scope(|scope| {
            let reads: Vec<_> = flows
                .into_iter()
                .map(|flow| scope.spawn(|| flow.facts(room)))
                .collect();
            reads
                .into_iter()
                .map(|one| one.join().unwrap_or_else(|why| panic::resume_unwind(why)))
                .collect::<Vec<_>>()
        });
        let (mut crates, mut missing) = (Vec::new(), BTreeSet::new());
        for one in read {
            match one {
                Ok(facts) => crates.push(facts),
                Err(why) => {
                    missing.insert(why);
                }
            }
        }
        // One that was compiled a second time, with its tests or without, is there by the other.
        let there: BTreeSet<&str> = crates.iter().map(CrateFacts::root).collect();
        missing.retain(|one| !there.contains(one.root.as_str()));
        CommitCode {
            crates: CrateFacts::each_once(crates),
            missing: missing.into_iter().collect(),
        }
    }
}

impl CrateFlow {
    /// What its file in `room` holds. A build's own bytes were looked at before they came there.
    fn facts(self, room: &Path) -> Result<CrateFacts, NoCode> {
        let read = match self.code {
            CodeIn::None(why) => Err(why),
            CodeIn::File(name) => fs::read(room.join(&name.0))
                .map_err(|error| format!("its file is not read: {error}"))
                .and_then(|bytes| {
                    CrateFacts::of(bytes).map_err(|error| error.to_string())
                }),
        };
        read.map_err(|why| NoCode {
            root: self.root,
            why,
        })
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

    /// That of an index in `folder`, which stands.
    pub(crate) fn at(folder: PathBuf, room: u64) -> Staging {
        Staging { folder, room }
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
        if bytes.len() as u64 > most {
            return Err(NotLaid::TooMuch(most >> 20));
        }
        if digest(&bytes) != told {
            return Err(NotLaid::Another);
        }
        Ok(CodeIn::File(self.keep(&bytes)?))
    }

    /// Lays these bytes, which other people's code may have written, once they are a crate's code.
    pub(crate) fn keep(&mut self, bytes: &[u8]) -> Result<FlowName, NotLaid> {
        let size = bytes.len() as u64;
        let most = MOST.min(self.room);
        if size > most {
            return Err(NotLaid::TooMuch(most >> 20));
        }
        CrateFacts::checked(bytes).map_err(NotLaid::Bad)?;
        let name = FlowName::of(bytes);
        let path = self.folder.join(&name.0);
        if !path.try_exists()? {
            path.replace_synced(bytes)?;
            self.room -= size;
        }
        Ok(name)
    }
}

/// Where the files lie that an index names, until a shelf takes them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Staged {
    /// In the folder of the build, whose next one empties it.
    InBuild(PathBuf),
    /// In a folder that goes with the last copy of the index.
    Apart(Arc<Laid>),
}

impl Staged {
    pub(crate) fn folder(&self) -> &Path {
        match self {
            Staged::InBuild(folder) => folder,
            Staged::Apart(laid) => &laid.0,
        }
    }
}

/// A folder that goes with this value.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Laid(PathBuf);

impl Drop for Laid {
    fn drop(&mut self) {
        if let Err(error) = self.0.remove_own() {
            tracing::warn!(folder = %self.0.display(), %error, "what a build laid stays");
        }
    }
}

impl Index {
    /// Whether a file holds the code of one of its crates.
    pub fn has_code(&self) -> bool {
        !self.flow_names().is_empty()
    }

    /// Moves the files of its crates' code from its build's folder to `folder`, in the place of what lies there. Where they
    /// do not go, it says so of each crate.
    pub fn lay_at(&mut self, folder: &Path) {
        let Some(staged) = self.staged.take() else {
            return;
        };
        let moved = folder
            .remove_own()
            .and_then(|()| self.move_code(staged.folder(), folder));
        if let Err(error) = moved {
            tracing::warn!(folder = %folder.display(), %error, "the code of no crate is handed on");
            let why = format!("its file is not handed on: {error}");
            let lost = self.flow_names().into_iter();
            self.lose(&lost.map(|name| (name, why.clone())).collect());
        }
    }

    /// Moves those files from one folder to another, which may be a mount of its own.
    fn move_code(&self, from: &Path, to: &Path) -> io::Result<()> {
        match fs::rename(from, to) {
            Err(error) if error.kind() == ErrorKind::CrossesDevices => {
                to.make_own()?;
                for name in self.flow_names() {
                    fs::copy(from.join(&name.0), to.join(&name.0))?;
                }
                Ok(())
            }
            moved => moved,
        }
    }

    /// The same with the files of its crates' code in `folder`, which goes with the last copy of it.
    pub fn laid_in(self, folder: PathBuf) -> Index {
        Index {
            staged: Some(Staged::Apart(Arc::new(Laid(folder)))),
            ..self
        }
    }

    /// Says of each crate whose file is `lost` why it has no code.
    pub(crate) fn lose(&mut self, lost: &BTreeMap<FlowName, String>) {
        for one in self.flows.iter_mut().flatten() {
            if let CodeIn::File(name) = &one.code
                && let Some(why) = lost.get(name)
            {
                one.code = CodeIn::None(why.clone());
            }
        }
    }
}

/// Why the file of a crate's code is not laid.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NotLaid {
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
