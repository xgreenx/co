//! What the lints find in the contracts of a change: they read the syntax tree that solc prints of both its sides, and
//! build nothing.

mod calls;
mod code;
mod compiler;
mod guards;
mod holes;
mod stored;
mod tree;
mod walk;

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::{
        Component,
        Path,
        PathBuf,
    },
};

use co_core::CommandRunner;

pub use self::guards::Switched;
use self::{
    code::Code,
    compiler::{
        CompileError,
        Compiled,
        Project,
        Settings,
    },
    guards::{
        Guards,
        Sources,
    },
    holes::Hole,
    stored::Loosened,
    tree::Place,
    walk::Walk,
};
use crate::{
    find::{
        Find,
        Found,
        LintName,
        Linted,
    },
    lints::{
        CONTRACT_HOLE,
        LOOSENED_CHECK,
        LintMode,
        LintRules,
    },
};

/// The settings of a Foundry project.
const SETTINGS: &str = "foundry.toml";
/// The folders of what is never deployed.
const TESTS: [&str; 3] = ["mocks", "test", "tests"];

/// The text of each file of a commit, by its path in the repository.
pub type Texts = BTreeMap<String, String>;

/// A clone whose contracts are read.
pub struct Solidity<'c> {
    /// The clone, with its libraries.
    pub clone: &'c Path,
    /// The home folder, below which forge keeps the compilers.
    pub home: &'c Path,
    /// What starts forge and solc.
    pub runner: &'c dyn CommandRunner,
    /// Which compilers may start.
    pub rules: &'c LintRules,
}

/// What a lint says of a place, before its line is known.
struct Asks {
    /// What the find is known by.
    key: String,
    /// The sentence.
    says: String,
}

/// What a change's contracts give.
#[derive(Debug, Default)]
pub struct InContracts {
    /// What the lints say that read them.
    pub linted: Linted,
    /// The projects to which the change adds a guard, each ready to have it switched off.
    pub switched: Vec<Switched>,
}

/// What was read of one side of a project.
#[derive(Default)]
struct Looked {
    finds: Vec<Found>,
    guards: Guards,
    sources: Sources,
}

/// One side of a project.
pub(crate) struct Side<'s> {
    /// Its contracts, tests aside, by their paths below the project.
    texts: BTreeMap<&'s str, &'s str>,
}

impl Solidity<'_> {
    const LINTS: [&'static str; 2] = [CONTRACT_HOLE, LOOSENED_CHECK];

    /// Whether the file at `path` tells something of a repository's contracts.
    pub fn reads(path: &str) -> bool {
        let path = Path::new(path);
        path.extension().is_some_and(|kind| kind == "sol") || path.ends_with(SETTINGS)
    }

    /// Whether one of the lints for contracts does something by `rules`.
    pub fn asked(rules: &LintRules) -> bool {
        Solidity::LINTS
            .iter()
            .any(|lint| rules.mode(lint) != LintMode::Off)
    }

    /// What a change gives that had the files `before` and has the files `after`, those that [`Solidity::reads`]. Where
    /// a project does not read, no lint has looked.
    pub fn read(&self, before: &Texts, after: &Texts) -> InContracts {
        let mut all = Linted::default();
        let mut switched = Vec::new();
        for folder in Solidity::projects(after) {
            match self.project(folder, before, after) {
                Ok((finds, guards)) => {
                    all.finds.extend(finds);
                    switched.extend(guards);
                }
                Err(why) => all.unread.push(Solidity::unread(folder, &why)),
            }
        }
        if all.unread.is_empty() {
            all.read = Solidity::LINTS.map(LintName::fixed).into();
        }
        InContracts {
            linted: all,
            switched,
        }
    }

    /// The folder of each project that has a settings file in `texts`; it ends in a slash or is empty.
    fn projects(texts: &Texts) -> impl Iterator<Item = &str> {
        let settings = texts
            .keys()
            .filter(|path| Path::new(path).ends_with(SETTINGS));
        settings.filter_map(|path| path.strip_suffix(SETTINGS))
    }

    /// Says that the project in `folder` did not read.
    fn unread(folder: &str, why: &CompileError) -> String {
        format!("the contracts below ./{folder}: {why}")
    }

    fn at(&self, folder: &str) -> Project<'_> {
        Project {
            folder: self.clone.join(folder),
            home: self.home,
            runner: self.runner,
            rules: self.rules,
        }
    }

    /// What it adds to the project in `folder`, which ends in a slash or is empty: what the lints find, and the guards.
    fn project(
        &self,
        folder: &str,
        before: &Texts,
        after: &Texts,
    ) -> Result<(Vec<Found>, Option<Switched>), CompileError> {
        let project = self.at(folder);
        let settings = project.settings()?;
        let before = Side::of(before, folder, &settings.src);
        let after = Side::of(after, folder, &settings.src);
        if before.texts == after.texts {
            return Ok((Vec::new(), None));
        }
        let before = before
            .looked(&project, &settings)
            .map_err(|why| CompileError::Before(Box::new(why)))?;
        let mut stood: BTreeSet<(LintName, String)> = before
            .finds
            .into_iter()
            .map(|found| (found.lint, found.find.key))
            .collect();
        let Looked {
            mut finds,
            guards,
            sources,
        } = after.looked(&project, &settings)?;
        finds
            .retain(|found| !stood.remove(&(found.lint.clone(), found.find.key.clone())));
        for found in &mut finds {
            found.file.insert_str(0, folder);
        }
        let switched = Switched::of(folder, guards.since(&before.guards), &sources);
        Ok((finds, switched))
    }
}

impl<'s> Side<'s> {
    /// The side whose files are `texts`, of the project in `folder` with its contracts in `src`.
    fn of(texts: &'s Texts, folder: &str, src: &Path) -> Side<'s> {
        // The project's own folder is `.` there, which starts no path.
        let src: PathBuf = src
            .components()
            .filter(|part| *part != Component::CurDir)
            .collect();
        let contracts = texts.iter().filter_map(|(path, text)| {
            let path = path.strip_prefix(folder)?;
            let file = Path::new(path);
            let tested = file.components().any(|part| {
                matches!(part, Component::Normal(name) if TESTS.iter().any(|test| name == *test))
            });
            let is_test = tested || path.ends_with(".t.sol") || path.ends_with(".s.sol");
            let is_contract = path.ends_with(".sol") && file.starts_with(&src);
            (is_contract && !is_test).then_some((path, text.as_str()))
        });
        Side {
            texts: contracts.collect(),
        }
    }

    /// What the lints find in it, by file and line, and its guards.
    fn looked(
        &self,
        project: &Project<'_>,
        settings: &Settings,
    ) -> Result<Looked, CompileError> {
        // solc refuses a question without files.
        if self.texts.is_empty() {
            return Ok(Looked::default());
        }
        let trees = project.trees(settings, &self.texts)?;
        let sources = Sources::of(project, &trees, self);
        Ok(Looked {
            finds: self.read(&trees),
            guards: Guards::of(&trees, &sources, self),
            sources,
        })
    }

    /// What the lints find in `trees`, those of its files and of what they import.
    fn read(&self, trees: &BTreeMap<String, Compiled>) -> Vec<Found> {
        let own = self.texts.keys().copied().collect();
        let code = Code::of(trees, &own);
        let mut calls = Vec::new();
        let mut loosened = BTreeSet::new();
        for contract in code.deployed() {
            let entries = contract.entries.iter();
            let seen: Vec<_> = entries
                .map(|entry| Walk::of(&code, &contract, entry))
                .collect();
            loosened.extend(Loosened::among(&code, &contract, &seen));
            calls.extend(seen);
        }
        let mut finds: Vec<Found> = Vec::new();
        let mut asked = BTreeSet::new();
        for one in loosened {
            let Loosened {
                setter,
                changes,
                checker,
                stores,
                ..
            } = &one;
            // A setter that a library or a base gives stands there; its check is the project's.
            let place = match code.file(one.setter_at) {
                Some(_) => one.setter_at,
                None => one.check_at,
            };
            let key = format!("{}: {setter} {changes} {checker}", code.around(place));
            if !asked.insert(key.clone()) {
                continue;
            }
            let Some((check_file, check_line)) = self.line(&code, one.check_at) else {
                continue;
            };
            let says = format!(
                "`{setter}` changes {changes}, which `{checker}` checks at {check_file}:{check_line} before it stores {stores}"
            );
            finds.extend(self.found(&code, place, LOOSENED_CHECK, Asks { key, says }));
        }
        let mut met: BTreeMap<String, usize> = BTreeMap::new();
        for (place, hole, function) in Hole::among(&code, &calls) {
            let key = format!("{function}: {hole:?}");
            let nth = met.entry(key.clone()).or_default();
            *nth += 1;
            let key = if *nth == 1 {
                key
            } else {
                format!("{key} {nth}")
            };
            let says = hole.to_string();
            finds.extend(self.found(&code, place, CONTRACT_HOLE, Asks { key, says }));
        }
        finds.sort_by(|a, b| (&a.file, a.find.line).cmp(&(&b.file, b.find.line)));
        finds
    }

    /// The file and the line of `place`, where it is one of its files.
    fn line(&self, code: &Code<'s>, place: Place) -> Option<(&'s str, usize)> {
        let file = code.file(place)?;
        let (file, text) = self.texts.get_key_value(file)?;
        let before = text.as_bytes().get(..place.start)?;
        Some((
            file,
            before.iter().filter(|byte| **byte == b'\n').count() + 1,
        ))
    }

    fn found(
        &self,
        code: &Code<'s>,
        place: Place,
        lint: &'static str,
        Asks { key, says }: Asks,
    ) -> Option<Found> {
        let (file, line) = self.line(code, place)?;
        Some(Found {
            lint: LintName::fixed(lint),
            file: file.to_owned(),
            find: Find { line, key, says },
        })
    }
}
