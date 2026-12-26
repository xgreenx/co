//! Contracts in Solidity: who calls whom, out of the syntax tree that solc prints of a Foundry project. Nothing of the project
//! is started, neither forge nor a program that its settings name.

mod calls;
mod code;
mod project;
mod text;
mod tree;

use crate::{
    Files,
    Index,
    Kind,
    Place,
    Source,
    contracts::{
        calls::Reader as Calls,
        code::{
            Code,
            Deployed,
        },
        project::Project,
        tree::{
            Id,
            Node,
            Role,
        },
    },
    index::{
        Call,
        How,
        Item,
    },
    reader::Reader,
    texts::Texts,
};
use co_core::{
    Command,
    Env,
    Refusal,
    Refuses,
    RunError,
};
use co_solc::{
    SolcError,
    Sources,
};
use std::{
    collections::{
        BTreeSet,
        HashMap,
    },
    path::Path,
    time::Duration,
};

pub(crate) use text::{
    Outside,
    defines,
};

/// How long git may take to name the commits of the submodules.
const GIT: Duration = Duration::from_secs(20);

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

/// Whether what the contracts are compiled with stands in `file`: the project's settings.
pub(crate) fn is_setting(file: &str) -> bool {
    let name = file.rsplit('/').next();
    matches!(name, Some(project::SETTINGS | project::REMAPPINGS))
}

/// The reader of contracts.
#[derive(Clone, Copy, Debug)]
pub struct Contracts<'c> {
    /// The home folder, below which forge keeps the compilers.
    pub home: &'c Path,
    /// The sha256 of each file that may start as solc beside the official builds.
    pub sums: &'c [String],
}

/// Why contracts gave no index.
#[derive(Debug, thiserror::Error)]
pub enum NoContracts {
    /// Git did not give the files.
    #[error(transparent)]
    Git(#[from] RunError),
    /// The settings do not read.
    #[error("the contracts' foundry.toml does not read")]
    Settings,
    /// The folder is not there.
    #[error("the folder of the contracts does not read")]
    Folder,
    /// A path of the settings, or a link, leaves the repository.
    #[error("the contracts lead out of their repository, so they are not read")]
    Outside,
    /// No compiler fits.
    #[error("the contracts name no version of solc that co knows")]
    NoVersion,
    /// The compiler may not start, or another failure of ours.
    #[error(transparent)]
    Solc(SolcError),
    /// The compiler refused them.
    #[error(
        "solc refuses the contracts as they stand at that commit; is every library checked out?"
    )]
    Refused,
}

impl Refuses for NoContracts {}

impl From<SolcError> for NoContracts {
    fn from(error: SolcError) -> NoContracts {
        match error {
            // Its words may be the contracts' own.
            SolcError::Refused(_) => NoContracts::Refused,
            error => NoContracts::Solc(error),
        }
    }
}

impl Reader for Contracts<'_> {
    fn reads(&self, paths: &[String]) -> bool {
        !Project::folders(paths).is_empty()
    }

    fn heads_whole(&self) -> bool {
        true
    }

    fn index(&self, at: &Files<'_>) -> Result<Index, Refusal> {
        self.read(at).map_err(Refusal::of)
    }
}

impl Contracts<'_> {
    /// The index of all contracts of `files`.
    pub fn read(&self, files: &Files<'_>) -> Result<Index, NoContracts> {
        let paths = files.paths()?;
        let mut index = Index {
            commit: files.commit.clone(),
            items: Vec::new(),
            traits: Vec::new(),
            used: BTreeSet::new(),
            test_modules: BTreeSet::new(),
            gaps: Vec::new(),
            outside: None,
            source: Source::default(),
        };
        let tests = paths.iter().filter(|path| is_test(path));
        let tests = files.texts(tests.map(String::as_str))?;
        let commit = Commit {
            files,
            paths: &paths,
            tests: Tests::of(&tests),
        };
        let mut refused = Vec::new();
        for folder in Project::folders(&paths) {
            if let Err(why) = self.add(folder, &commit, &mut index) {
                refused.push(why);
            }
        }
        // One that does not read leaves the others.
        if index.items.is_empty()
            && let Some(why) = refused.pop()
        {
            return Err(why);
        }
        index
            .gaps
            .extend(refused.iter().map(|why| format!("Of one project: {why}.")));
        index.gaps.extend(self.moved(files)?);
        Ok(index)
    }

    /// Adds the project in `folder` of `commit` to `index`.
    fn add(
        &self,
        folder: &str,
        commit: &Commit<'_>,
        index: &mut Index,
    ) -> Result<(), NoContracts> {
        let project = Project::read(folder, commit.files, commit.paths)?;
        if project.own.is_empty() {
            return Ok(());
        }
        let texts = project.texts.iter();
        let texts = texts
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        let sources = Sources {
            texts: &texts,
            remappings: &project.remappings,
            evm_version: project.evm_version.as_deref(),
            folder: None,
        };
        let solc = project.compiler(self.home, self.sums)?;
        let trees = solc.trees::<Node>(&sources, commit.files.runner)?;
        let trees = trees.iter().map(|(path, one)| (path.as_str(), &one.unit));
        let code = Code::of(trees, &project.own);
        Laid::of(&project, &code, &commit.tests).add_to(index);
        Ok(())
    }

    /// Says which submodules stand at another commit in the folder than the contracts name.
    fn moved(&self, files: &Files<'_>) -> Result<Option<String>, RunError> {
        let command = Command::git(["submodule", "status"], GIT)
            .cwd(files.clone)
            .env(Env::current().real().for_repo());
        let told = files.runner.run(&command)?.checked()?.stdout;
        let told = String::from_utf8_lossy(&told);
        let moved = told.lines().filter_map(|line| line.strip_prefix('+'));
        let moved: Vec<String> = moved
            .filter_map(|line| line.split(' ').nth(1))
            .map(|path| format!("`{}`", path.escape_debug()))
            .collect();
        Ok((!moved.is_empty()).then(|| {
            format!(
                "Read with another commit than the contracts name of {}.",
                moved.join(", ")
            )
        }))
    }
}

/// A commit with what is read of it once for all its projects.
struct Commit<'c> {
    files: &'c Files<'c>,
    /// The path of each of its files.
    paths: &'c [String],
    tests: Tests<'c>,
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
            _ if node.is("ModifierDefinition") || !node.is_open() => None,
            _ if node.is("FunctionDefinition") && !node.is_implemented => None,
            _ => (around.is("library") || runs()).then_some(Kind::Route),
        }
    }

    /// Puts its declarations and who calls them into `index`.
    fn add_to(&self, index: &mut Index) {
        let deployed = self.code.deployed();
        let reader = Calls::of(self.code, &deployed);
        let own = self.code.declared.iter();
        let mut own: Vec<(&str, usize, Id)> = own
            .filter(|(id, _)| self.code.is_own(**id))
            .map(|(id, one)| (one.file, one.node.src.start, *id))
            .collect();
        own.sort_unstable();
        let mut numbers: HashMap<Id, u32> = HashMap::new();
        for (_, _, id) in &own {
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
                is_type: false,
                test: false,
                entry,
                off: false,
                tested,
                callers: Vec::new(),
            });
        }
        let calls = reader.calls();
        for ((id, by), at) in &calls.all {
            let (Some(item), Some(by_number)) = (numbers.get(id), numbers.get(by)) else {
                continue;
            };
            let file = self.code.declared.get(by).map_or("", |one| one.file);
            for (at, how) in at.iter().filter(|_| id != by) {
                let call = Call {
                    by: *by_number,
                    line: self.line(file, *at),
                    how: *how,
                };
                index.call(*item, call);
            }
        }
        self.add_doors(index, &reader, &numbers);
        index.gaps.extend(self.blind(&calls.blind));
    }

    /// Adds what the contracts inherit from their libraries and somebody outside can call, where it reaches their own code.
    fn add_doors(
        &self,
        index: &mut Index,
        reader: &Calls<'_, '_>,
        numbers: &HashMap<Id, u32>,
    ) {
        for (at, deployed) in reader.deployed.iter().enumerate() {
            let line = deployed.contract.line.iter();
            let line = line.filter_map(|id| self.code.contracts.get(id));
            let given = line.filter(|one| !self.project.own.contains(one.file));
            for id in given.flat_map(|one| &one.own) {
                let Some(one) = self.code.declared.get(id) else {
                    continue
                };
                let open = one.node.is("FunctionDefinition")
                    && one.node.sort != "constructor"
                    && one.node.is_open();
                if !open || !deployed.has(*id) {
                    continue;
                }
                let reached = reader.reaches(Some(at), *id);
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
        if let Some(item) = self.items.get_mut(item as usize)
            && !item.callers.contains(&call)
        {
            item.callers.push(call);
        }
    }
}
