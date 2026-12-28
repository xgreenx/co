//! Contracts in Solidity: who calls whom, out of the syntax tree that solc prints of a Foundry project. Nothing of the project
//! is started, neither forge nor a program that its settings name.

mod calls;
mod code;
mod lints;
mod project;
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
        },
        lints::{
            Look,
            Said,
        },
        project::Project,
        solc::{
            Installed,
            SolcError,
            Sources,
        },
        tree::{
            Id,
            Node,
            Role,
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
    },
    libraries::{
        Store,
        Whole,
    },
    texts::Texts,
};
use co_core::{
    CommandRunner,
    Refuses,
    RunError,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    fs,
    io,
    path::Path,
    time::Instant,
};

/// Whether `file` holds contracts.
pub(crate) fn is_contract(file: &str) -> bool {
    file.ends_with(".sol")
}

/// Whether the contracts in `file` are never deployed: they test others, stand in for them, or start a deployment.
pub(crate) fn is_test(file: &str) -> bool {
    let beside = |part: &str| matches!(part, "mocks" | "script" | "test" | "tests");
    is_contract(file)
        && (file.ends_with(".t.sol")
            || file.ends_with(".s.sol")
            || file.split('/').any(beside))
}

/// Whether `file` holds contracts that are deployed and no library's, so that the lints ask about them.
pub(crate) fn is_asked(file: &str) -> bool {
    let is_library = |part: &str| matches!(part, "lib" | "node_modules");
    is_contract(file) && !is_test(file) && !file.split('/').any(is_library)
}

/// Whether what the contracts are compiled with stands in `file`: the project's settings.
pub(crate) fn is_setting(file: &str) -> bool {
    let name = file.rsplit('/').next();
    matches!(name, Some(project::SETTINGS | project::REMAPPINGS))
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
    /// No compiler here fits.
    #[error("solc {0} is not installed, by which the contracts are read")]
    NotInstalled(String),
    /// Compilers that fit are here, and none fits all files.
    #[error("the contracts ask for different versions of solc, {0}, and are read by one")]
    Versions(String),
    /// Every contract needs what is not there.
    #[error("{0}")]
    Lacking(String),
    /// The compiler gave no trees.
    #[error(transparent)]
    Solc(#[from] SolcError),
}

impl Refuses for NoContracts {}

impl NoContracts {
    /// What it means for the index of a commit; `others` wrote the contracts, whose words are not told.
    fn part(self, others: bool) -> NoPart {
        let mut said = match &self {
            NoContracts::Lacking(_) if others => {
                "the contracts import what is not there".to_owned()
            }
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
            NoContracts::NotInstalled(_) => NoPart::NotInstalled(said),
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
                let within = (bounds, Instant::now());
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
        let tests = paths.iter().filter(|path| is_test(path));
        let store = Store::in_folder(&folder, fence.as_ref(), files.runner)?;
        let mut whole = Whole::of(files, store)?;
        let tests = whole.texts(tests.map(String::as_str))?;
        let mut commit = Commit {
            paths: &paths,
            tests: Tests::of(&tests),
            whole,
            installed: Installed::below(self.home).map_err(failed(self.home))?,
            empty: &empty,
            fence: fence.as_ref(),
            runner: files.runner,
        };
        let mut index = Index {
            commit: files.commit.clone(),
            items: Vec::new(),
            files: Some(BTreeSet::new()),
            gaps: Vec::new(),
            unread: BTreeMap::new(),
            outside: None,
            lints: None,
            shapes: None,
            tests: None,
            source: Source::default(),
        };
        let mut refused = Vec::new();
        let mut said = Said::default();
        for folder in Project::folders(&paths) {
            match commit.add(folder, &mut index, &mut said) {
                Ok(()) => {}
                Err(NoContracts::Part(
                    why @ (NoPart::ForNow(_) | NoPart::NoNetwork(_)),
                )) => return Err(why),
                Err(why) => refused.push((folder, why)),
            }
        }
        let missing = commit.whole.missing.iter();
        index.gaps.extend(
            missing.map(|(at, why)| format!("The library `{at}` was not read: {why}.")),
        );
        // One that does not read leaves the others.
        if index.items.is_empty()
            && let Some((_, why)) = refused.pop()
        {
            return Err(why.part(self.whose.is_others()));
        }
        for (folder, why) in refused {
            let what = match folder.trim_end_matches('/') {
                "" => {
                    "The contracts at the top of the repository were not read".to_owned()
                }
                folder => format!("The contracts in `{folder}` were not read"),
            };
            let why = why.part(self.whose.is_others());
            index.gaps.push(format!("{what}: {why}."));
            if let NoPart::InCommit(why) = why {
                index.unread.insert(what, why);
            }
        }
        index.lints = Some(said.into());
        Ok(index)
    }
}

impl Contracts<'_> {
    /// Whether `paths`, those of a commit, hold a project of contracts.
    pub(crate) fn is_among(paths: &[String]) -> bool {
        !Project::folders(paths).is_empty() && paths.iter().any(|path| is_contract(path))
    }
}

/// A commit with what is read of it once for all its projects.
struct Commit<'c> {
    /// The path of each of its files.
    paths: &'c [String],
    tests: Tests<'c>,
    whole: Whole<'c>,
    installed: Installed,
    /// The folder that solc starts in.
    empty: &'c Path,
    fence: Option<&'c Fence>,
    runner: &'c dyn CommandRunner,
}

impl Commit<'_> {
    /// Adds the project in `folder` to `index`, and what the lints find in it to `said`.
    fn add(
        &mut self,
        folder: &str,
        index: &mut Index,
        said: &mut Said,
    ) -> Result<(), NoContracts> {
        let project = Project::read(folder, self.paths, &mut self.whole)?;
        let lacks = project.lacking.as_ref().map(|lacking| {
            let files = match lacking.files {
                1 => "1 file of contracts was".to_owned(),
                files => format!("{files} files of contracts were"),
            };
            let (import, by) = (&lacking.import, &lacking.by);
            format!("{files} not read, for want of what is imported, such as `{import}` in {by}")
        });
        if project.own.is_empty() {
            return lacks.map_or(Ok(()), |lacks| Err(NoContracts::Lacking(lacks)));
        }
        let sources = Sources {
            texts: &project.texts,
            remappings: project.remappings(),
            evm_version: project.evm_version.as_deref(),
        };
        let solc = project.compiler(&self.installed)?;
        let trees = match self.fence {
            None => solc.trees(&sources, self.empty, self.runner)?,
            Some(fence) => {
                let may = May {
                    starts: vec![solc.0.clone()],
                    ..May::default()
                };
                let fenced = fence.lets(may, self.runner);
                solc.trees(&sources, self.empty, &fenced)?
            }
        };
        let nodes = trees.nodes.iter().map(|(path, tree)| (path.as_str(), tree));
        let code = Code::of(nodes, &project.own, self.fence)?;
        let laid = Laid::of(&project, &code, &self.tests);
        let before = index.items.len();
        if let Err(why) = laid.add_to(index) {
            // Without their callers they would look as if nobody named them.
            index.items.truncate(before);
            return Err(why.into());
        }
        let read = project.own.iter().map(|path| format!("{folder}{path}"));
        index.files.get_or_insert_default().extend(read);
        index.gaps.extend(lacks.map(|lacks| format!("{lacks}.")));
        // Who calls whom is known without them.
        let told = match trees.units {
            Ok(units) => Look::at(&laid, &trees.nodes)
                .tell(&units)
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
        Ok(())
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
        let takes: Vec<&str> = one.node.takes().collect();
        Some(match several {
            true => format!("{contract}::{own}({})", takes.join(",")),
            false => format!("{contract}::{own}"),
        })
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

    /// Puts its declarations and who calls them into `index`.
    fn add_to(&self, index: &mut Index) -> Result<(), NoPart> {
        let deployed = self.code.deployed()?;
        let reader = Calls::of(self.code, &deployed)?;
        let own = self.code.declared.iter();
        let mut own: Vec<(&str, usize, Id)> = own
            .filter(|(id, _)| self.code.is_own(**id))
            .map(|(id, one)| (one.file, one.node.src.start, *id))
            .collect();
        own.sort_unstable();
        let mut numbers: HashMap<Id, u32> = HashMap::new();
        for (_, _, id) in &own {
            self.code.limits.hold(0)?;
            let (Some(name), Some((at, first, last))) =
                (self.name(*id), self.stands(*id))
            else {
                continue;
            };
            let entry = self.door(*id, &deployed).map(|kind| (kind, name.clone()));
            let tested = entry.is_some() && self.is_tested(*id);
            numbers.insert(*id, index.next());
            index.items.push(Item {
                name,
                at,
                first,
                last,
                is_type: self.code.is_type(*id),
                test: false,
                entry,
                off: false,
                tested,
                callers: Vec::new(),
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
            for (line, how) in lines {
                let by = *by_number;
                index.call(*item, Call { by, line, how });
            }
        }
        self.add_doors(index, &reader, &numbers)?;
        index.gaps.extend(self.blind(&calls.blind));
        Ok(())
    }

    /// Adds what the contracts inherit from their libraries and somebody outside can call, where it reaches their own code.
    fn add_doors(
        &self,
        index: &mut Index,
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
                let number = index.next();
                let line = place.line;
                index.items.push(Item {
                    entry: Some((Kind::Route, name.clone())),
                    name,
                    at: place,
                    first,
                    last,
                    is_type: false,
                    test: false,
                    off: false,
                    tested,
                    callers: Vec::new(),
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

    /// Notes that `call` names the item `item`.
    fn call(&mut self, item: u32, call: Call) {
        if let Some(item) = self.items.get_mut(item as usize) {
            item.callers.push(call);
        }
    }
}
