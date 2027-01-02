//! Contracts in Solidity: who calls whom, out of the syntax tree that solc prints of a project. Nothing of the project
//! is started, neither forge nor a program that its settings name.

mod calls;
mod code;
mod lints;
pub(crate) mod project;
mod solc;
mod tree;

pub(crate) use self::lints::Guard;
pub use self::lints::Switched;
use crate::{
    Files,
    Index,
    Kind,
    NoPart,
    Place,
    Reader,
    Source,
    Whose,
    contracts::{
        calls::Reader as Calls,
        code::{
            Code,
            Deployed,
            Limits,
        },
        lints::{
            Look,
            Said,
        },
        project::{
            Folders,
            Pass,
            Project,
        },
        solc::{
            Installed,
            Solc,
            SolcError,
            Sources,
            Trees,
            Version,
        },
        tree::{
            Id,
            Node,
            Role,
            Span,
        },
    },
    fence::{
        Fence,
        FenceError,
        May,
    },
    index::{
        Call,
        Cut as _,
        How,
        Item,
        What,
    },
    libraries::{
        Store,
        Whole,
    },
    missing::Missing,
    rules::Rules,
    testcode::TestFiles,
    texts::Texts,
};
use co_core::{
    CommandRunner,
    Refuses,
    RunError,
    SolidityPath as _,
    pattern,
    regex::Regex,
};
use std::{
    cell::Cell,
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    fmt,
    fs,
    io,
    path::Path,
    sync::LazyLock,
    time::Instant,
};

/// The short names of numbers.
static SHORT: LazyLock<Regex> = pattern!(r"\b(u?int)\b");

/// How often a compiler is asked about the same files, each time without those that it found a fault in.
const MOST_ASKED: usize = 10;

/// Whether what the contracts are compiled with stands in `file`: the project's settings, or what marks its folder.
pub(crate) fn is_setting(file: &str) -> bool {
    let name = file.rsplit('/').next();
    name.is_some_and(|name| name == project::SETTINGS || project::MARKS.contains(&name))
}

/// Reads contracts, with its files in a folder of its own.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Contracts<'c> {
    /// The folder.
    pub(crate) folder: &'c Path,
    /// Whose code it is.
    pub(crate) whose: Whose,
    /// The home folder, below which forge keeps the compilers.
    pub(crate) home: &'c Path,
}

/// Why contracts gave no index.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NoContracts {
    /// Another part of the reading gave none.
    #[error(transparent)]
    Part(#[from] NoPart),
    /// The settings do not read.
    #[error("the contracts' foundry.toml does not read")]
    Settings,
    /// A path of the settings leaves the repository.
    #[error("the contracts lead out of their repository, so they are not read")]
    Outside,
    /// There are more remappings than each import can be compared with.
    #[error("the contracts have too many remappings")]
    Remappings,
    /// What the settings name is no version.
    #[error("the contracts' foundry.toml names no version of solc")]
    NoVersion,
    /// The compiler that fits is not here.
    #[error(
        "solc {0} is not installed, by which the contracts are read; `svm install {0}` installs it"
    )]
    NotInstalled(Version),
    /// No compiler is here, and the contracts name none.
    #[error(
        "no solc is installed, by which the contracts are read; `svm install <version>` installs one"
    )]
    NoSolc,
    /// What the contracts ask for together.
    #[error(
        "no version of solc is known that fits {0}, which the contracts ask for together"
    )]
    NoneFits(String),
    /// Every contract needs what is not there.
    #[error("{0}")]
    Lacking(String),
    /// The compiler finds a fault in them.
    #[error("{}: {}", .0, .0.says)]
    Refused(Refused),
    /// The compiler gave no trees.
    #[error(transparent)]
    Solc(#[from] SolcError),
}

impl Refuses for NoContracts {}

/// What a compiler finds in contracts that it refuses. Told without its words, which may be those of the contracts.
#[derive(Clone, Debug)]
pub(crate) struct Refused {
    by: Version,
    /// The number of the fault.
    code: Option<u32>,
    says: String,
    /// Whether the contracts allow a compiler of an older line too.
    may_be_older: bool,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "solc {} refuses the contracts", self.by)?;
        if let Some(code) = self.code {
            write!(f, " with error {code}")?;
        }
        match self.may_be_older {
            true => write!(f, ", and an older one that they allow may read them"),
            false => Ok(()),
        }
    }
}

impl NoContracts {
    /// What it means for the index of a commit; `others` wrote the contracts, whose words are not told. The compilers stand below
    /// the folder `home`.
    fn part(self, others: bool, home: &Path) -> NoPart {
        let mut said = match &self {
            NoContracts::Lacking(_) if others => {
                "the contracts import what is not there".to_owned()
            }
            NoContracts::Refused(refused) if others => refused.to_string(),
            NoContracts::Solc(_) if others => {
                "solc gave no tree of the contracts".to_owned()
            }
            _ => self.to_string(),
        };
        if others {
            said.cut();
        }
        match self {
            NoContracts::Part(part) => part,
            NoContracts::NotInstalled(version) => {
                NoPart::not_installed(said, Solc::places(home, version))
            }
            NoContracts::NoSolc => NoPart::not_installed(said, Installed::folders(home)),
            NoContracts::Solc(SolcError::Run(RunError::Spawn { .. })) => {
                NoPart::ForNow(said)
            }
            _ => NoPart::InCommit(said),
        }
    }
}

impl Fence {
    /// Refuses code once the time of the build is up.
    pub(crate) fn has_time(&self) -> Result<(), NoPart> {
        match self.is_over() {
            true => Err(NoPart::InCommit(
                "its code takes longer to read than a build may".to_owned(),
            )),
            false => Ok(()),
        }
    }
}

impl From<FenceError> for NoPart {
    fn from(error: FenceError) -> NoPart {
        NoPart::ForNow(error.to_string())
    }
}

impl Reader for Contracts<'_> {
    fn reads(&self, paths: &[String]) -> bool {
        Contracts::is_among(paths)
    }

    fn index(&self, files: &Files<'_>) -> Result<Index, NoPart> {
        let failed = |path: &Path| {
            let path = path.display().to_string();
            move |error: io::Error| NoPart::ForNow(format!("{path}: {error}"))
        };
        let folder = self.folder.canonicalize().map_err(failed(self.folder))?;
        let empty = folder.join("empty");
        fs::create_dir_all(&empty).map_err(failed(&empty))?;
        let fence = match self.whose.bounds() {
            None => None,
            Some(bounds) => {
                let within = (self.whose.wall(), bounds, Instant::now());
                Some(Fence::around(
                    &folder,
                    // Solc ends where it is not told which folder it is in.
                    vec![empty.clone()],
                    within,
                    files.runner,
                )?)
            }
        };
        let paths = files.paths()?;
        let (rules, unruled) = Rules::or_usual(files, self.whose.is_others())?;
        let test_files = TestFiles::of(&rules);
        let tests = paths
            .iter()
            .filter(|path| path.is_solidity() && test_files.hold(path));
        let store = Store::in_folder(&folder, fence.as_ref(), files.runner)?;
        let mut whole = Whole::of(files, store)?;
        let tests = whole.texts(tests.map(String::as_str))?;
        let folders = Folders::of(&paths).with_tests(&test_files);
        let sources = whole.texts(folders.sources().iter().map(String::as_str))?;
        let folders = folders.with_sources(&paths, &sources);
        let projects = folders.projects(&paths);
        let settings = Folders::settings(&projects);
        let mut commit = Commit {
            paths: &paths,
            folders: &folders,
            settings: whole.texts(settings.iter().map(String::as_str))?,
            tests: Tests::of(&tests),
            whole,
            installed: Installed::below(self.home).map_err(failed(self.home))?,
            empty: &empty,
            fence: fence.as_ref(),
            quoted: Cell::default(),
            runner: files.runner,
        };
        let mut index = Index {
            commit: files.commit.clone(),
            items: Vec::new(),
            files: Some(BTreeSet::new()),
            gaps: unruled.into_iter().collect(),
            unread: BTreeMap::new(),
            ignored: BTreeMap::new(),
            absent: BTreeSet::new(),
            later: false,
            is_lost: false,
            outside: None,
            test_files: test_files.clone(),
            lints: None,
            shapes: None,
            tests: None,
            remarks: None,
            flows: None,
            staged: None,
            source: Source::default(),
        };
        let mut refused = Vec::new();
        let mut said = Said::default();
        for folder in projects {
            match commit.add(folder, &mut index, &mut said) {
                Ok(parts) => refused.extend(parts),
                Err(NoContracts::Part(why @ NoPart::ForNow(_))) => return Err(why),
                Err(why) => {
                    let what =
                        Missing::Contracts(folder.trim_end_matches('/')).to_string();
                    refused.push(Left {
                        each: vec![what.clone()],
                        what,
                        why,
                    });
                }
            }
        }
        let others = self.whose.is_others();
        let refused = refused.into_iter();
        let refused: Vec<(String, Vec<String>, NoPart)> = refused
            .map(|left| (left.what, left.each, left.why.part(others, self.home)))
            .collect();
        // What was parsed is worth an index where the cause lies in the contracts, so that no other try reads more.
        let by_code = |why: &NoPart| matches!(why, NoPart::InCommit(_));
        let is_final = refused.iter().all(|(_, _, why)| by_code(why))
            && commit.whole.missing.values().all(by_code);
        let is_told = is_final && !said.parsed.is_empty();
        if index.items.is_empty() && !refused.is_empty() && !is_told {
            let whys = refused.into_iter().map(|(_, _, why)| why);
            // With a library that comes later the contracts may be read.
            let missing = commit.whole.missing.into_values();
            let later = missing.filter(|why| matches!(why, NoPart::NoNetwork(_)));
            return Err(NoPart::of(whys.chain(later)));
        }
        for (at, why) in commit.whole.missing {
            let what = format!("The library `{at}` was not read");
            match why {
                NoPart::InCommit(why) => index.gaps.push(format!("{what}: {why}.")),
                why => index.leave_out(what, why),
            }
        }
        for (what, each, why) in refused {
            index.gaps.push(format!("{what}: {why}."));
            for one in each {
                index.miss(one, why.clone());
            }
        }
        index.lints = Some(said.into());
        Ok(index)
    }
}

impl Contracts<'_> {
    /// Whether `paths`, those of a commit, hold a project of contracts.
    pub(crate) fn is_among(paths: &[String]) -> bool {
        paths.iter().any(|path| path.is_solidity())
            && Folders::of(paths).hold_projects(paths)
    }

    /// Why the compilers below the folder `home` can't read each contract in `files`, by what these say themselves: what they
    /// import is not looked at, so that no library is fetched.
    pub(crate) fn lacks(
        files: &Files<'_>,
        home: &Path,
    ) -> Result<BTreeSet<String>, NoPart> {
        let paths = files.paths()?;
        let (rules, _) = Rules::or_usual(files, true)?;
        let folders = Folders::of(&paths).with_tests(&TestFiles::of(&rules));
        let sources = files.texts(folders.sources().iter().map(String::as_str))?;
        let folders = folders.with_sources(&paths, &sources);
        let projects = folders.projects(&paths);
        let settings = Folders::settings(&projects);
        let settings = files.texts(settings.iter().map(String::as_str))?;
        let installed = Installed::below(home)
            .map_err(|error| NoPart::ForNow(format!("{}: {error}", home.display())))?;
        let quoted = Cell::default();
        let mut lacks = BTreeSet::new();
        for folder in projects {
            let read = (paths.as_slice(), &folders, &settings);
            let project = match Project::own_alone(folder, read, files) {
                Ok(project) if project.own.is_empty() => continue,
                Ok(project) => project,
                Err(NoContracts::Part(why)) => return Err(why),
                Err(why) => {
                    lacks.insert(why.to_string());
                    continue;
                }
            };
            match project.passes(&installed, &Limits::of(None, &quoted)) {
                Ok(passes) => {
                    let whys = passes.into_iter().filter_map(|pass| pass.solc.err());
                    lacks.extend(whys.map(|why| why.to_string()));
                }
                Err(NoContracts::Part(why)) => return Err(why),
                Err(why) => {
                    lacks.insert(why.to_string());
                }
            }
        }
        Ok(lacks)
    }
}

/// The files that a compiler could not read, with the reason of the first.
type LeftOut = (Vec<String>, NoContracts);

/// Contracts that were not read.
struct Left {
    /// They, in one sentence without its full stop.
    what: String,
    /// The same of each by itself.
    each: Vec<String>,
    why: NoContracts,
}

/// A commit with what is read of it once for all its projects.
struct Commit<'c> {
    /// The path of each of its files.
    paths: &'c [String],
    folders: &'c Folders<'c>,
    /// The settings of all its projects.
    settings: Texts,
    tests: Tests<'c>,
    whole: Whole<'c>,
    installed: Installed,
    /// The folder that solc starts in.
    empty: &'c Path,
    fence: Option<&'c Fence>,
    /// How many bytes of the contracts their guards repeat so far.
    quoted: Cell<usize>,
    runner: &'c dyn CommandRunner,
}

impl Commit<'_> {
    /// Adds the project in `folder` to `index`, and what the lints find in it to `said`. Of one that several compilers read it
    /// tells what was not read, with the reason.
    fn add(
        &mut self,
        folder: &str,
        index: &mut Index,
        said: &mut Said,
    ) -> Result<Vec<Left>, NoContracts> {
        let read = (self.paths, self.folders, &self.settings);
        let project = Project::read(folder, read, &mut self.whole)?;
        let mut own = Said::default();
        let refused = match self.compile(&project, index, &mut own) {
            Err(why @ NoContracts::Part(NoPart::ForNow(_))) => return Err(why),
            told => told,
        };
        // Why a compiler left them out is told, so a parser that refuses them too has nothing to add.
        if let Err(why @ NoContracts::Part(NoPart::ForNow(_))) =
            self.parse(&project.parsed(), &mut own)
        {
            return Err(why);
        }
        said.join(own);
        refused
    }

    /// Has the contracts of `project` parsed alone where a compiler left one of them out. What the lints find then that need no
    /// types stands for all of them, so that a block in one that compiles is known in one that does not.
    fn parse(&self, project: &Project, said: &mut Said) -> Result<(), NoContracts> {
        let path = |file: &String| format!("{}{file}", project.folder);
        if project
            .own
            .iter()
            .all(|file| said.read.contains(&path(file)))
        {
            return Ok(());
        }
        let mut parsed = Said::default();
        let limits = Limits::of(self.fence, &self.quoted);
        for Pass { files, solc } in project.passes(&self.installed, &limits)? {
            let Ok(solc) = solc else { continue };
            let mut project = project.part(&files);
            let trees = match self.asked(&mut project, solc) {
                Ok((trees, _)) => trees,
                Err(NoContracts::Part(why)) => return Err(why.into()),
                Err(_) => continue,
            };
            let nodes = trees.nodes.iter().map(|(path, tree)| (path.as_str(), tree));
            let code = Code::of(nodes, &project.own, (self.fence, &self.quoted))?;
            let laid = Laid::of(&project, &code, &self.tests);
            parsed.join(Look::at(&laid, &trees.nodes).tell_parsed()?);
        }
        said.join_parsed(parsed);
        Ok(())
    }

    /// Adds `project` to `index` as the compilers read it, and what the lints find in it to `said`; tells what was not read,
    /// with the reason.
    fn compile(
        &self,
        project: &Project,
        index: &mut Index,
        said: &mut Said,
    ) -> Result<Vec<Left>, NoContracts> {
        let folder = &project.folder;
        let lacks = project.lacking.as_ref().map(|lacking| {
            let files = match lacking.files {
                1 => "1 file of contracts was".to_owned(),
                files => format!("{files} files of contracts were"),
            };
            let (import, by) = (&lacking.import, &lacking.by);
            format!("{files} not read, for want of what is imported, such as `{import}` in {by}")
        });
        index.gaps.extend(project.left_out());
        if project.own.is_empty() {
            return lacks.map_or(Ok(Vec::new()), |lacks| Err(NoContracts::Lacking(lacks)));
        }
        index.gaps.extend(lacks.map(|lacks| format!("{lacks}.")));
        let mut refused = Vec::new();
        let mut known = Known::new();
        let limits = Limits::of(self.fence, &self.quoted);
        for Pass { files, solc } in project.passes(&self.installed, &limits)? {
            let own = project.own.iter();
            let own = own.filter(|file| files.contains(file.as_str())).cloned();
            let own = own.collect();
            let read = solc.and_then(|solc| {
                self.read(project.part(&files), solc, (index, &mut known), said)
            });
            match read {
                Ok(left) => refused.extend(left),
                Err(NoContracts::Part(why @ NoPart::ForNow(_))) => return Err(why.into()),
                Err(why) => refused.push((own, why)),
            }
        }
        // One that another compiler read is not missing.
        let is_read = |file: &String| {
            let file = format!("{folder}{file}");
            let read = index.files.as_ref();
            read.is_some_and(|read| read.contains(&file))
        };
        let refused = refused.into_iter().filter_map(|(files, why)| {
            let files: Vec<String> =
                files.into_iter().filter(|file| !is_read(file)).collect();
            (!files.is_empty()).then(|| Left {
                what: project::unread(folder, &files),
                each: files
                    .chunks(1)
                    .map(|file| project::unread(folder, file))
                    .collect(),
                why,
            })
        });
        Ok(refused.collect())
    }

    /// The trees that `solc` gives of `project`, by one question.
    fn trees(&self, project: &Project, solc: &Solc) -> Result<Trees, SolcError> {
        let sources = Sources {
            texts: &project.texts,
            remappings: project.remappings(),
            evm_version: project.evm_version.as_deref(),
            are_parsed: project.is_parsed,
        };
        let Some(fence) = self.fence else {
            return solc.trees(&sources, self.empty, self.runner);
        };
        let may = May {
            starts: vec![solc.program.clone()],
            ..May::default()
        };
        solc.trees(&sources, self.empty, &fence.lets(may, self.runner))
    }

    /// The trees of `project` as `solc` reads it. The files in which it finds a fault are left out with all that import them,
    /// and told with the first fault.
    fn asked(
        &self,
        project: &mut Project,
        solc: &Solc,
    ) -> Result<(Trees, Option<LeftOut>), NoContracts> {
        let mut left = Vec::new();
        let mut first: Option<Refused> = None;
        let mut asked = 1;
        let trees = loop {
            let (code, says, files) = match self.trees(project, solc) {
                Err(SolcError::Refused { code, says, files }) => (code, says, files),
                told => break told?,
            };
            let refused = first.get_or_insert_with(|| Refused {
                by: solc.version,
                code,
                says,
                may_be_older: project.may_be_older(&files, solc.version),
            });
            let held = project.texts.len();
            left.extend(project.leave(files));
            if project.own.is_empty()
                || project.texts.len() == held
                || asked == MOST_ASKED
            {
                return Err(NoContracts::Refused(refused.clone()));
            }
            asked += 1;
            if let Some(fence) = self.fence {
                fence.has_time()?;
            }
        };
        let left = first.map(|refused| (left, NoContracts::Refused(refused)));
        Ok((trees, left))
    }

    /// Adds the files of `project` to `index` as `solc` reads them, and what the lints find in them to `said`; tells those
    /// that were left out, with the reason.
    fn read(
        &self,
        mut project: Project,
        solc: &Solc,
        (index, known): (&mut Index, &mut Known),
        said: &mut Said,
    ) -> Result<Option<LeftOut>, NoContracts> {
        let (trees, left) = self.asked(&mut project, solc)?;
        let project = &project;
        let folder = &project.folder;
        let nodes = trees.nodes.iter().map(|(path, tree)| (path.as_str(), tree));
        let code = Code::of(nodes, &project.own, (self.fence, &self.quoted))?;
        let laid = Laid::of(project, &code, &self.tests);
        let before = index.items.len();
        if let Err(why) = laid.add_to(index, known) {
            // Without their callers they would look as if nobody named them.
            index.items.truncate(before);
            for item in &mut index.items {
                item.callers.retain(|call| (call.by as usize) < before);
            }
            known.retain(|_, item| (*item as usize) < before);
            return Err(why.into());
        }
        let read = project.own.iter().map(|path| format!("{folder}{path}"));
        index.files.get_or_insert_default().extend(read);
        // Who calls whom is known without them.
        let told = match trees.units {
            Ok(units) => Look::at(&laid, &trees.nodes)
                .tell(&units, solc.version)
                .map_err(|why| why.to_string()),
            // What it says may hold the words of others.
            Err(_) if self.fence.is_some() => {
                Err("their trees have another form".to_owned())
            }
            Err(why) => Err(why.to_string()),
        };
        match told {
            Ok(told) => said.join(told),
            Err(why) => index.gaps.push(format!(
                "The lints did not read the contracts in `./{folder}`: {why}."
            )),
        }
        Ok(left)
    }
}

/// The words of each file of tests.
struct Tests<'t>(Vec<BTreeSet<&'t str>>);

impl<'t> Tests<'t> {
    fn of(texts: &'t Texts) -> Tests<'t> {
        let words = |text: &'t String| {
            let words =
                text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$');
            words.filter(|word| !word.is_empty()).collect()
        };
        Tests(texts.values().map(words).collect())
    }

    /// Whether one of them names `word`.
    fn know(&self, word: &str) -> bool {
        self.0.iter().any(|words| words.contains(word))
    }

    /// Whether one of them names both.
    fn name(&self, contract: &str, function: &str) -> bool {
        self.0
            .iter()
            .any(|words| words.contains(contract) && words.contains(function))
    }
}

/// Where a declaration of a project begins: its file, and the byte there.
type Begins = (String, usize);

/// The numbers of a project's items in the index: each by its declaration, and by the contract that inherits it where it is
/// that one's door. A file that several compilers read gives each of them once.
type Known = HashMap<(Begins, Option<Begins>), u32>;

/// A project's contracts with the numbers that their declarations get in the index.
struct Laid<'c, 't> {
    project: &'c Project,
    code: &'c Code<'t>,
    tests: &'c Tests<'c>,
    /// Where each line of a file begins.
    lines: HashMap<&'c str, Vec<usize>>,
    /// The project's contracts of a name that several bear.
    alike: BTreeSet<&'t str>,
}

impl<'c, 't> Laid<'c, 't> {
    fn of(project: &'c Project, code: &'c Code<'t>, tests: &'c Tests<'c>) -> Self {
        let begins = |text: &str| {
            let ends = text.bytes().enumerate().filter(|(_, byte)| *byte == b'\n');
            [0].into_iter().chain(ends.map(|(at, _)| at + 1)).collect()
        };
        let mut names = BTreeSet::new();
        let own = code.contracts.values();
        let own = own.filter(|one| project.own.contains(one.file));
        let alike = own
            .map(|one| one.node.name.as_str())
            .filter(|name| !names.insert(*name))
            .collect();
        let texts = project.texts.iter();
        Laid {
            project,
            code,
            tests,
            lines: texts
                .map(|(path, text)| (path.as_str(), begins(text)))
                .collect(),
            alike,
        }
    }

    /// The line of the byte `at` of `file`, from 1.
    fn line(&self, file: &str, at: usize) -> u32 {
        let begins = self.lines.get(file).map_or(&[][..], Vec::as_slice);
        u32::try_from(begins.partition_point(|begin| *begin <= at)).unwrap_or(u32::MAX)
    }

    /// The contract as it is known: with its file where another has its name.
    fn contract(&self, contract: &Node, file: &str) -> String {
        let name = &contract.name;
        match self.alike.contains(name.as_str()) {
            true => format!("{}:{name}", file.rsplit('/').next().unwrap_or(file)),
            false => name.clone(),
        }
    }

    /// The name of the declaration `id`: `Shop::pay`, with what it takes where its contract has several of that name.
    fn name(&self, id: Id) -> Option<String> {
        let one = self.code.declared.get(&id)?;
        let own = one.node.called();
        let Some(around) = self.code.around(id) else {
            return Some(own.to_owned());
        };
        let contract = self.contract(around.node, around.file);
        let beside = around.own.iter().filter(|other| **other != id);
        let mut beside = beside.filter_map(|other| self.code.declared.get(other));
        let several = beside.any(|other| other.node.called() == own);
        let takes = one.node.parameters();
        let takes: Vec<String> = takes
            .map(|node| self.written_type(one.file, node))
            .collect();
        Some(match several {
            true => format!("{contract}::{own}({})", takes.join(",")),
            false => format!("{contract}::{own}"),
        })
    }

    /// The type that the variable `node` of `file` is written with; `uint` is the short word for `uint256`.
    fn written_type(&self, file: &str, node: &Node) -> String {
        let Some(Span { start, length, .. }) = node.at(Role::Type).map(|of| of.src)
        else {
            return String::new();
        };
        let text = self.project.texts.get(file);
        let text = text.and_then(|text| text.get(start..start + length));
        let words = text.unwrap_or_default().split_whitespace();
        let text = words.collect::<Vec<_>>().join(" ");
        let whole = SHORT.replace_all(&text, "${1}256");
        whole.into_owned()
    }

    /// The place of the declaration `id`, and its lines, its comment's included.
    fn stands(&self, id: Id) -> Option<(Place, u32, u32)> {
        let one = self.code.declared.get(&id)?;
        let src = one.node.src;
        let line = self.line(one.file, src.start);
        let last = self.line(one.file, src.start + src.length.saturating_sub(1));
        let comment = one.node.at(Role::Documentation);
        let first = comment.map_or(line, |node| self.line(one.file, node.src.start));
        let file = format!("{}{}", self.project.folder, one.file);
        Some((Place { file, line }, first.min(line), last))
    }

    /// Whether the declaration `id` is where somebody outside comes in.
    fn door(&self, id: Id, deployed: &[Deployed<'_>]) -> Option<Kind> {
        let one = self.code.declared.get(&id)?;
        let node = one.node;
        let around = self.code.around(id)?;
        let runs = || deployed.iter().any(|deployed| deployed.has(id));
        match node.sort.as_str() {
            "constructor" => runs().then_some(Kind::Deployment),
            _ if self.code.is_type(id) => None,
            _ if node.is("ModifierDefinition") || !node.is_open() => None,
            _ if node.is("FunctionDefinition") && !node.is_implemented => None,
            _ => (around.is("library") || runs()).then_some(Kind::Route),
        }
    }

    /// Where the declaration `id` begins.
    fn begins(&self, id: Id) -> Option<Begins> {
        let one = self.code.declared.get(&id)?;
        Some((one.file.to_owned(), one.node.src.start))
    }

    /// Puts its declarations and who calls them into `index`, those that `known` does not hold.
    fn add_to(&self, index: &mut Index, known: &mut Known) -> Result<(), NoPart> {
        let before = index.next();
        let deployed = self.code.deployed()?;
        let reader = Calls::of(self.code, &deployed)?;
        let own = self.code.declared.iter();
        let mut own: Vec<(&str, usize, Id)> = own
            .filter(|(id, _)| self.code.is_own(**id))
            .map(|(id, one)| (one.file, one.node.src.start, *id))
            .collect();
        own.sort_unstable();
        let mut numbers: HashMap<Id, u32> = HashMap::new();
        for (file, start, id) in &own {
            self.code.limits.hold(0)?;
            let (Some(name), Some((at, first, last))) =
                (self.name(*id), self.stands(*id))
            else {
                continue;
            };
            let entry = self.door(*id, &deployed).map(|kind| (kind, name.clone()));
            let tested = entry.is_some() && self.is_tested(*id);
            let number = index.next();
            let begins = ((*file).to_owned(), *start);
            let number = *known.entry((begins, None)).or_insert(number);
            numbers.insert(*id, number);
            if let Some(item) = index.items.get_mut(number as usize) {
                // A contract that only this compiler reads may deploy it.
                item.entry = item.entry.take().or(entry);
                item.tested |= tested;
                continue;
            }
            index.items.push(Item {
                name,
                at,
                first,
                last,
                what: self.code.what(*id),
                test: false,
                entry,
                off: false,
                tested,
                callers: Vec::new(),
                parts: None,
            });
        }
        let calls = reader.calls()?;
        for ((id, by), at) in &calls.all {
            let (Some(item), Some(by_number)) = (numbers.get(id), numbers.get(by)) else {
                continue;
            };
            let file = self.code.declared.get(by).map_or("", |one| one.file);
            // Several may stand on one line.
            let at = at.iter().filter(|_| id != by);
            let lines: BTreeSet<(u32, How)> =
                at.map(|(at, how)| (self.line(file, *at), *how)).collect();
            let is_known = *item < before && *by_number < before;
            for (line, how) in lines {
                let by = *by_number;
                let call = Call { by, line, how };
                if !is_known || !index.is_told(*item, call) {
                    index.call(*item, call);
                }
            }
        }
        self.add_doors((index, known), &reader, &numbers)?;
        index.gaps.extend(self.blind(&calls.blind));
        Ok(())
    }

    /// Adds what the contracts inherit from their libraries and somebody outside can call, where it reaches their own code.
    fn add_doors(
        &self,
        (index, known): (&mut Index, &mut Known),
        reader: &Calls<'_, '_>,
        numbers: &HashMap<Id, u32>,
    ) -> Result<(), NoPart> {
        for (at, deployed) in reader.deployed.iter().enumerate() {
            let line = deployed.contract.line.iter();
            let line = line.filter_map(|id| self.code.contracts.get(id));
            let given = line.filter(|one| !self.project.own.contains(one.file));
            for id in given.flat_map(|one| &one.own) {
                self.code.limits.hold(0)?;
                let Some(one) = self.code.declared.get(id) else {
                    continue
                };
                let open = one.node.is("FunctionDefinition")
                    && one.node.sort != "constructor"
                    && one.node.is_open();
                if !open || !deployed.has(*id) {
                    continue;
                }
                let reached = reader.reaches(Some(at), *id)?;
                let Some((place, first, last)) =
                    self.stands(*id).filter(|_| !reached.is_empty())
                else {
                    continue;
                };
                let own = self.code.contracts.get(&deployed.contract.id);
                let contract = own.map_or("", |one| one.file);
                let contract = self.contract(deployed.contract, contract);
                let name = format!("{contract}::{}", one.node.called());
                let tested = self.tests.name(&deployed.contract.name, one.node.called());
                let line = place.line;
                let Some(begins) = self.begins(*id) else {
                    continue;
                };
                let by = self.code.contracts.get(&deployed.contract.id);
                let by = by.map(|one| (one.file.to_owned(), one.node.src.start));
                let number = index.next();
                if *known.entry((begins, by)).or_insert(number) != number {
                    continue;
                }
                index.items.push(Item {
                    entry: Some((Kind::Route, name.clone())),
                    name,
                    at: place,
                    first,
                    last,
                    what: What::Function,
                    test: false,
                    off: false,
                    tested,
                    callers: Vec::new(),
                    parts: None,
                });
                for item in reached.iter().filter_map(|id| numbers.get(id)) {
                    let call = Call {
                        by: number,
                        line,
                        how: How::Picked,
                    };
                    index.call(*item, call);
                }
            }
        }
        Ok(())
    }

    /// Whether a test names it and its contract, or one that inherits from that.
    fn is_tested(&self, id: Id) -> bool {
        let Some(one) = self.code.declared.get(&id) else {
            return false;
        };
        let own = one.node.called();
        let contracts = self.code.contracts.values();
        let mut line = contracts
            .filter(|contract| one.of.is_some_and(|of| contract.node.line.contains(&of)));
        line.any(|contract| match own {
            // Whoever deploys it calls it.
            "constructor" => self.tests.name(&contract.node.name, "new"),
            own => self.tests.name(&contract.node.name, own),
        })
    }

    /// Says that a call names neither a contract nor a function, where one does.
    fn blind(&self, calls: &BTreeSet<(Id, usize)>) -> Option<String> {
        let mut at = calls.iter().filter_map(|(id, at)| {
            let one = self.code.declared.get(id)?;
            let line = self.line(one.file, *at);
            let folder = &self.project.folder;
            let at = Place {
                file: format!("{folder}{}", one.file),
                line,
            };
            Some(format!("such as in `{}` at {at}", self.name(*id)?))
        });
        let such = at.next()?;
        let calls = match calls.len() {
            1 => "1 call goes".to_owned(),
            calls => format!("{calls} calls go"),
        };
        Some(format!(
            "{calls} to an address chosen as the contract runs, {such}: what stands there is not known."
        ))
    }
}

impl Index {
    /// The number of the next item.
    fn next(&self) -> u32 {
        u32::try_from(self.items.len()).unwrap_or(u32::MAX)
    }

    /// Whether `call` is among those of the item `item`.
    fn is_told(&self, item: u32, call: Call) -> bool {
        let item = self.items.get(item as usize);
        item.is_some_and(|item| item.callers.contains(&call))
    }

    /// Notes that `call` names the item `item`.
    fn call(&mut self, item: u32, call: Call) {
        if let Some(item) = self.items.get_mut(item as usize) {
            item.callers.push(call);
        }
    }
}
