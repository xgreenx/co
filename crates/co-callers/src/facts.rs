//! The facts of a repository's crates joined: what an indexer would write of the same code.

use crate::{
    index::PartKind,
    scip::{
        Document,
        Occurrence,
        PartNamed,
    },
};
use co_facts::{
    Facts,
    How,
    Item,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    ops::RangeInclusive,
};

/// What cargo builds a crate for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Role {
    /// Other crates name its items.
    Library,
    /// Somebody starts it.
    Program,
    /// A run of the tests starts it: a test program, or an example or a bench with tests of its own.
    Tests,
    /// An example or a bench that no run of the tests starts by itself.
    Beside,
}

/// A program, library, test program, example or bench of a package.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Target {
    /// The package.
    pub(crate) package: String,
    /// The package's folder, by its path in the repository.
    pub(crate) folder: String,
    /// The crate's name, as code writes it.
    pub(crate) name: String,
    /// Its first file, by its path in the repository.
    pub(crate) root: String,
    /// The folder of the workspace by which it was compiled.
    pub(crate) workspace: String,
    /// What cargo builds it for.
    pub(crate) role: Role,
    /// What cargo makes of it.
    pub(crate) made: Made,
}

/// What cargo makes of a crate, each but the library by cargo's name for it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) enum Made {
    /// What other crates can name the items of.
    Library,
    Program(String),
    Test(String),
    Example(String),
    Bench(String),
}

impl Made {
    /// Its test program in `package`, as nextest names it.
    pub(crate) fn tested_as(&self, package: &str) -> String {
        match self {
            Made::Library => package.to_owned(),
            Made::Test(name) => format!("{package}::{name}"),
            Made::Program(name) => format!("{package}::bin/{name}"),
            Made::Example(name) => format!("{package}::example/{name}"),
            Made::Bench(name) => format!("{package}::bench/{name}"),
        }
    }

    /// Its own name; the library's is not kept.
    pub(crate) fn name(&self) -> Option<&String> {
        match self {
            Made::Library => None,
            Made::Program(name)
            | Made::Test(name)
            | Made::Example(name)
            | Made::Bench(name) => Some(name),
        }
    }

    /// Whether code writes its name as `name`.
    pub(crate) fn is_named(&self, name: &str) -> bool {
        self.name().is_none_or(|own| own.replace('-', "_") == name)
    }
}

/// The names of each file, in the form of an indexer's.
#[derive(Debug, Default)]
pub(crate) struct Joined {
    files: BTreeMap<String, Held>,
}

/// What a file names.
#[derive(Debug, Default)]
struct Held {
    names: BTreeSet<Name>,
    parts: BTreeSet<Part>,
}

/// A variant or a field at a line.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Part {
    line: u32,
    /// The symbol of its type.
    of: String,
    name: String,
    defines: Option<PartKind>,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Name {
    line: u32,
    symbol: String,
    defines: Option<(u32, u32)>,
}

/// The traits of clap by whose derives a command is known.
const CLAP: [&str; 2] = ["Parser", "Subcommand"];

/// The last name of a path.
pub(crate) fn last(path: &str) -> &str {
    // What the name is generic over stands behind it.
    let path = path.strip_suffix('>').map_or(path, |path| {
        let mut depth = 1_u32;
        let opens = path.char_indices().rev().find(|(_, letter)| {
            match letter {
                '>' => depth += 1,
                '<' => depth -= 1,
                _ => {}
            }
            depth == 0
        });
        opens
            .and_then(|(at, _)| path.get(..at))
            .unwrap_or(path)
            .trim_end_matches(':')
    });
    path.rsplit("::").next().unwrap_or(path)
}

/// The crate that a path begins in: `<co_core::at::At as core::fmt::Display>::fmt` stands in the type's, and that of a type
/// of no crate, as `<T as gull::Asks>::ask`, in the trait's.
pub(crate) fn crate_of(path: &str) -> &str {
    let of = path.trim_start_matches(['<', '&', '[', '(']);
    let path = match of.split_once(" as ") {
        Some((held, by)) if path.starts_with('<') && !held.contains("::") => by,
        _ => of,
    };
    path.split("::").next().unwrap_or(path)
}

/// The crates of a repository and the symbols of their items.
pub(crate) struct Crates<'c> {
    /// The package of each crate of another repository, by the crate's name.
    packages: &'c BTreeMap<String, String>,
    /// The symbol of each item, by its path, of each crate.
    own: Vec<HashMap<&'c str, String>>,
    /// The same of the libraries, which every crate may name.
    shared: HashMap<&'c str, String>,
}

impl<'c> Crates<'c> {
    pub(crate) fn of(
        crates: &'c BTreeMap<Target, Vec<Facts>>,
        packages: &'c BTreeMap<String, String>,
    ) -> Crates<'c> {
        let own = crates.iter().map(|(target, compiled)| {
            let items = compiled.iter().flat_map(|facts| {
                facts
                    .items
                    .iter()
                    .filter_map(|item| Some((facts.path(item.path)?, item)))
            });
            items
                .map(|(path, item)| (path, target.symbol(item)))
                .collect::<HashMap<_, _>>()
        });
        let own: Vec<_> = own.collect();
        let libraries = crates
            .iter()
            .zip(&own)
            .filter(|((target, _), _)| target.role == Role::Library);
        let shared = libraries
            .flat_map(|(_, items)| {
                items.iter().map(|(path, symbol)| (*path, symbol.clone()))
            })
            .collect();
        Crates {
            packages,
            own,
            shared,
        }
    }

    /// The symbol of what the crate `number` calls `path`; none for what another repository holds.
    fn own_symbol(&self, number: usize, path: &str) -> Option<&str> {
        let own = self.own.get(number).and_then(|own| own.get(path));
        own.or_else(|| self.shared.get(path)).map(String::as_str)
    }

    /// The symbol of what the crate `number` calls `path`; none for a type of another repository.
    pub(crate) fn symbol(&self, number: usize, path: &str, how: How) -> Option<String> {
        if let Some(symbol) = self.own_symbol(number, path) {
            return Some(symbol.to_owned());
        }
        let library = crate_of(path);
        // Cargo names no package for the standard library.
        let package = self.packages.get(library).map_or(library, String::as_str);
        let called = matches!(how, How::Named | How::Trait);
        called.then(|| format!("rust-analyzer cargo {package} . {}().", last(path)))
    }
}

impl Target {
    /// Whether what `built` holds of it serves more than tests.
    pub(crate) fn serves(&self, built: &Facts) -> bool {
        matches!(self.role, Role::Library | Role::Program) && !built.with_tests
    }

    /// The symbol of `item`, in the form of [`crate::symbol::Symbol`].
    pub(crate) fn symbol(&self, item: &Item) -> String {
        format!(
            "rust-analyzer cargo {} {} {}",
            self.package, self.name, item.place
        )
    }
}

impl Joined {
    /// The code of `crates`, each with what the compiler said of it: once, and once more with its own tests.
    pub(crate) fn of(
        crates: &BTreeMap<Target, Vec<Facts>>,
        known: &Crates<'_>,
    ) -> Joined {
        let mut joined = Joined::default();
        for (number, (target, compiled)) in crates.iter().enumerate() {
            for facts in compiled {
                for item in &facts.items {
                    joined.take(known, (number, target), facts, item);
                }
            }
        }
        joined
    }

    fn take(
        &mut self,
        crates: &Crates<'_>,
        (number, target): (usize, &Target),
        facts: &Facts,
        item: &Item,
    ) {
        let Held { names, parts } = self.files.entry(item.file.clone()).or_default();
        // What stands in a macro's text has the place of the item that calls the macro.
        let within = |line: u32| match (item.first..=item.last).contains(&line) {
            true => line,
            false => item.line,
        };
        let variants = item.variants.iter();
        let variants = variants.map(|one| (&one.name, one.line, PartKind::Variant));
        let fields = item.fields.iter();
        let fields = fields.map(|one| (&one.name, one.line, PartKind::Field));
        parts.extend(variants.chain(fields).map(|(name, line, kind)| Part {
            line: within(line),
            of: target.symbol(item),
            name: name.clone(),
            defines: Some(kind),
        }));
        parts.extend(item.parts.iter().filter_map(|used| {
            Some(Part {
                line: within(used.line),
                of: crates.own_symbol(number, facts.path(used.of)?)?.to_owned(),
                name: facts.path(used.name)?.to_owned(),
                defines: None,
            })
        }));
        names.insert(Name {
            line: item.line,
            symbol: target.symbol(item),
            defines: Some((item.first, item.last)),
        });
        names.extend(item.variants.iter().map(|variant| Name {
            line: variant.line,
            symbol: format!("{}{}#", target.symbol(item), variant.name),
            defines: Some((variant.first, variant.last)),
        }));
        let derives = item.derives.iter().filter_map(|number| facts.path(*number));
        for derived in derives.filter(|path| crate_of(path).starts_with("clap")) {
            if CLAP.contains(&last(derived)) {
                names.insert(Name {
                    line: item.line,
                    symbol: format!(
                        "rust-analyzer cargo clap_derive . {}!",
                        last(derived)
                    ),
                    defines: None,
                });
            }
        }
        for used in &item.uses {
            let symbol = facts
                .path(used.path)
                .and_then(|path| crates.symbol(number, path, used.how));
            names.extend(symbol.map(|symbol| Name {
                line: within(used.line),
                symbol,
                defines: None,
            }));
        }
    }

    /// The names of each file, as an indexer's file gives them.
    pub(crate) fn documents(&self) -> Vec<Document<'_>> {
        let lines = |(first, last): (u32, u32)| -> RangeInclusive<u32> { first..=last };
        let files = self.files.iter().map(|(file, held)| Document {
            file,
            names: held
                .names
                .iter()
                .map(|name| Occurrence {
                    line: name.line,
                    // The facts tell none.
                    column: 0,
                    symbol: &name.symbol,
                    defines: name.defines.map(lines),
                })
                .collect(),
            parts: held
                .parts
                .iter()
                .map(|part| PartNamed {
                    line: part.line,
                    of: &part.of,
                    name: &part.name,
                    defines: part.defines,
                })
                .collect(),
        });
        files.collect()
    }
}
