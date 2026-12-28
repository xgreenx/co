//! What the lints find in the contracts of a project, by the trees that one run of solc printed.

mod branches;
mod calls;
mod code;
mod doubles;
mod flags;
mod guards;
mod holes;
mod loops;
mod stored;
mod tree;
mod twins;
mod unused;
mod walk;

pub use self::guards::Switched;
use self::{
    code::Code,
    holes::Hole,
    loops::Open,
    stored::Loosened,
    walk::Walk,
};
pub(crate) use self::{
    guards::Guard,
    tree::Unit,
};
use crate::{
    NoPart,
    contracts::{
        Laid,
        code::Declared,
        solc::Version,
        tree::{
            Id,
            Node,
            Span,
        },
    },
    lints::{
        Lints,
        Place,
        Places,
    },
};
use co_core::Made as _;
use std::collections::{
    BTreeMap,
    BTreeSet,
    HashMap,
    HashSet,
};

/// What the lints say of the contracts of a commit, one project after the other.
#[derive(Default)]
pub(crate) struct Said {
    /// The files that they read.
    pub(crate) read: BTreeSet<String>,
    /// What the lints find that need types.
    pub(crate) places: Vec<Place>,
    /// The files that were only parsed.
    pub(crate) parsed: BTreeSet<String>,
    /// What the others find, in the files of both kinds.
    pub(crate) plain: Vec<Place>,
    pub(crate) guards: Vec<Guard>,
    /// The files of `read` that read the word of their block.
    pub(crate) read_word: BTreeSet<String>,
}

impl Said {
    /// Takes in what they say of other files, or of some that another compiler read too: the same is said once of a line.
    pub(crate) fn join(&mut self, more: Said) {
        let Said {
            read,
            mut places,
            parsed,
            mut plain,
            mut guards,
            read_word,
        } = more;
        if !self.read.is_disjoint(&read) {
            let of = |one: &Place| (one.file.clone(), one.line, one.lint.clone());
            let told = self.places.iter().chain(&self.plain);
            let told: HashSet<_> = told.map(of).collect();
            for places in [&mut places, &mut plain] {
                places.retain(|one| !told.contains(&of(one)));
            }
            guards.retain(|one| {
                let mut known = self.guards.iter_mut();
                let same = known.find(|known| known.is_of(one));
                // What the older compiler knows both read.
                same.map(|known| known.word = known.word.max(one.word))
                    .is_none()
            });
        }
        self.read.extend(read);
        self.places.extend(places);
        self.parsed.extend(parsed);
        self.plain.extend(plain);
        self.guards.extend(guards);
        self.read_word.extend(read_word);
    }

    /// Takes in what they find in the same files, each of them `parsed` alone.
    pub(crate) fn join_parsed(&mut self, parsed: Said) {
        self.plain
            .retain(|place| !parsed.parsed.contains(&place.file));
        self.plain.extend(parsed.plain);
        self.parsed
            .extend(parsed.parsed.difference(&self.read).cloned());
    }
}

impl From<Said> for Lints {
    fn from(said: Said) -> Lints {
        let places = said.places.into_iter().chain(said.plain).collect();
        Lints::of_contracts(
            Places::of(places, said.read),
            said.parsed,
            said.guards,
            said.read_word,
        )
    }
}

/// A project as the lints look at it.
pub(crate) struct Look<'l, 't> {
    laid: &'l Laid<'l, 't>,
    /// The tree of each file, by its path.
    nodes: &'t BTreeMap<String, Node>,
    /// The path of each file, by the number that a place gives.
    files: HashMap<i64, &'t str>,
    /// The numbers of those that a program made.
    made: HashSet<i64>,
}

/// What a lint says of a place, before its line is known.
struct Asks {
    lint: &'static str,
    /// What the find is known by.
    of: Vec<String>,
    /// How large it is; none where its names say it all.
    size: Option<usize>,
    says: String,
}

impl From<tree::Place> for Span {
    fn from(place: tree::Place) -> Span {
        Span {
            start: place.start,
            length: place.length,
            source: place.source,
        }
    }
}

impl<'l, 't> Look<'l, 't> {
    pub(crate) fn at(
        laid: &'l Laid<'l, 't>,
        nodes: &'t BTreeMap<String, Node>,
    ) -> Look<'l, 't> {
        let files = nodes.iter();
        let texts = &laid.project.texts;
        let made = files.clone().filter(|(path, _)| {
            let text = texts.get(*path);
            text.is_some_and(|text| text.is_made())
        });
        Look {
            laid,
            nodes,
            made: made.map(|(_, node)| node.src.source).collect(),
            files: files
                .map(|(path, node)| (node.src.source, path.as_str()))
                .collect(),
        }
    }

    /// What the lints find; the calls are followed through `units`, which the compiler of `version` made.
    pub(crate) fn tell(
        &self,
        units: &BTreeMap<String, Unit>,
        version: Version,
    ) -> Result<Said, NoPart> {
        let places = [self.followed(units)?, self.unused()?, self.flags()?];
        let project = self.laid.project;
        let read_word = self.own().filter(|(_, node)| node.reads_word());
        Ok(Said {
            read_word: read_word
                .map(|(path, _)| format!("{}{path}", project.folder))
                .collect(),
            read: self.files_read(),
            places: places.into_iter().flatten().collect(),
            parsed: BTreeSet::new(),
            plain: self.plain()?,
            // Forge tries them by the project's tests.
            guards: match project.has_settings {
                true => Guard::all(project, units, version, &self.laid.code.limits)?,
                false => Vec::new(),
            },
        })
    }

    /// What the lints find that need no types, in contracts that were only parsed.
    pub(crate) fn tell_parsed(&self) -> Result<Said, NoPart> {
        Ok(Said {
            parsed: self.files_read(),
            plain: self.plain()?,
            ..Said::default()
        })
    }

    /// What the lints find that need no types: the same whether the contracts were compiled or only parsed.
    fn plain(&self) -> Result<Vec<Place>, NoPart> {
        let places = [
            self.twins()?,
            self.doubles()?,
            self.nested()?,
            self.branches()?,
        ];
        Ok(places.into_iter().flatten().collect())
    }

    /// The project's own files, by their paths in the repository.
    fn files_read(&self) -> BTreeSet<String> {
        let project = self.laid.project;
        let own = project.own.iter();
        own.map(|path| format!("{}{path}", project.folder))
            .collect()
    }

    /// Refuses once the time is up.
    fn has_time(&self) -> Result<(), NoPart> {
        self.laid.code.limits.hold(0)
    }

    /// Whether a person of the project wrote the declaration `id`: what a program made is mended where that is.
    fn is_written(&self, id: Id) -> bool {
        let code = self.laid.code;
        let made = |one: &Declared<'_>| self.made.contains(&one.node.src.source);
        code.is_own(id) && !code.declared.get(&id).is_some_and(made)
    }

    /// The trees of the project's own files.
    fn own(&self) -> impl Iterator<Item = (&'t str, &'t Node)> {
        let nodes = self.nodes.iter();
        nodes
            .filter(|(path, _)| self.laid.project.own.contains(*path))
            .map(|(path, node)| (path.as_str(), node))
    }

    /// The functions and modifiers of the project's own files, by where they stand.
    fn functions(&self) -> Vec<(Id, &'t Node)> {
        let code = self.laid.code;
        let declared = code.declared.iter().filter(|(id, one)| {
            let function = one.node.is("FunctionDefinition");
            self.is_written(**id) && (function || one.node.is("ModifierDefinition"))
        });
        let mut all: Vec<_> = declared.map(|(id, one)| (*id, one.node)).collect();
        all.sort_unstable_by_key(|(_, node)| (node.src.source, node.src.start));
        all
    }

    /// The text of `node`, with one blank for each run of them.
    fn text(&self, node: &Node) -> String {
        let Span {
            start,
            length,
            source,
        } = node.src;
        let file = self.files.get(&source).copied().unwrap_or_default();
        let text = self.laid.project.texts.get(file);
        let text = text.and_then(|text| text.get(start..start + length));
        let words = text.unwrap_or_default().split_whitespace();
        words.collect::<Vec<_>>().join(" ")
    }

    /// The type that the variable `node` is written with.
    fn written_type(&self, node: &Node) -> String {
        let file = self.files.get(&node.src.source).copied();
        self.laid.written_type(file.unwrap_or_default(), node)
    }

    /// The place at `at`, where it stands in a file of the project.
    fn place(&self, at: Span, asks: Asks) -> Option<Place> {
        let (file, line) = self.line(at)?;
        Some(Place {
            file,
            line,
            lint: asks.lint.to_owned(),
            of: asks.of,
            size: asks
                .size
                .map(|size| u32::try_from(size).unwrap_or(u32::MAX)),
            says: asks.says,
        })
    }

    /// The file in the repository and the line of `at`, where that is a file of the project.
    fn line(&self, at: Span) -> Option<(String, u32)> {
        let project = self.laid.project;
        let file = self.files.get(&at.source).copied()?;
        let file = Some(file).filter(|file| project.own.contains(*file))?;
        let line = self.laid.line(file, at.start);
        Some((format!("{}{file}", project.folder), line))
    }

    /// What is found by following each call from outside: holes, loosened checks, and what a loop does.
    fn followed(&self, units: &BTreeMap<String, Unit>) -> Result<Vec<Place>, NoPart> {
        let code = Code::of(units, &self.laid.project.own);
        let (mut calls, mut loosened) = (Vec::new(), BTreeSet::new());
        let mut open = BTreeSet::new();
        let limits = &self.laid.code.limits;
        for contract in code.deployed() {
            let entries = contract.entries.iter();
            let seen = entries
                .map(|entry| Walk::of(&code, &contract, entry, limits))
                .collect::<Result<Vec<_>, _>>()?;
            loosened.extend(Loosened::among(&code, &contract, &seen, limits)?);
            open.extend(Open::among(&code, &contract, &seen, limits)?);
            calls.extend(seen);
        }
        let mut places = Vec::new();
        let mut asked = BTreeSet::new();
        for one in loosened {
            self.has_time()?;
            let Loosened {
                setter,
                changes,
                checker,
                stores,
                ..
            } = &one;
            // A setter that a library or a base gives stands there; its check is the project's.
            let at = match code.file(one.setter_at) {
                Some(_) => one.setter_at,
                None => one.check_at,
            };
            let key = format!("{}: {setter} {changes} {checker}", code.around(at));
            if !asked.insert(key.clone()) {
                continue;
            }
            let Some((file, line)) = self.line(one.check_at.into()) else {
                continue;
            };
            let asks = Asks {
                lint: "loosened-check",
                of: vec![key],
                size: None,
                says: format!(
                    "`{setter}` changes {changes}, which `{checker}` checks at {file}:{line} before it stores {stores}"
                ),
            };
            places.extend(self.place(at.into(), asks));
        }
        for (at, hole, function) in Hole::among(&code, &calls, limits)? {
            let asks = Asks {
                lint: "contract-hole",
                of: vec![format!("{function}: {hole:?}")],
                size: None,
                says: hole.to_string(),
            };
            places.extend(self.place(at.into(), asks));
        }
        for Open { at, list, grows } in open {
            self.has_time()?;
            let function = code.around(at);
            let asks = Asks {
                lint: "open-list-loop",
                of: vec![format!("{function}: {list}")],
                size: None,
                says: format!(
                    "`{function}` goes over all of {list}, which anybody makes longer by `{grows}`"
                ),
            };
            places.extend(self.place(at.into(), asks));
        }
        Ok(places)
    }
}
