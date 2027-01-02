//! Makes an index out of a SCIP file and the text of the code it was made from.

use crate::{
    Kind,
    NoPart,
    Place,
    Source,
    commands::Commands,
    compiled::Compiled,
    doors::{
        Door,
        Doors,
    },
    facts::{
        Crates,
        Joined,
    },
    flows::Staged,
    index::{
        Call,
        How,
        Index,
        Item,
        TypePart,
        What,
    },
    known::Known,
    lines::is_public,
    links::Links,
    lints::{
        Elsewhere,
        Lints,
    },
    loaded::{
        self,
        Loaded,
    },
    missing::Missing,
    page::Page,
    rules::Rules,
    scip::{
        self,
        Document,
        NotScip,
    },
    script,
    symbol::Symbol,
    testcode::{
        TestCode,
        TestFiles,
    },
    tests::Tests,
    texts::{
        Files,
        MOST_TEXT,
        Texts,
    },
};
use co_core::{
    CommandRunner,
    Refuses,
    RunError,
    Sha,
};
use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    ops::RangeInclusive,
    path::Path,
};
use toml::de::Error as TomlError;

/// A name that the code defines.
#[derive(Clone, Debug)]
struct Defined<'s> {
    file: &'s str,
    lines: RangeInclusive<u32>,
    /// The line that holds the name itself.
    line: u32,
}

impl<'s> Defined<'s> {
    /// Puts `own`, another place of the same name, in the place of a build script's: cargo builds a package's `build.rs` as
    /// a program of its own, and an index names both one `main`.
    fn give_way(&mut self, own: Defined<'s>) {
        if is_build_script(self.file) && !is_build_script(own.file) {
            *self = own;
        }
    }
}

/// The names of the code and where each stands.
pub(crate) struct Code<'s> {
    /// What the compiler tells of it, which knows whom each call runs, through a trait too; none where an indexer read the
    /// code, which leaves out what runs by a trait.
    pub(crate) known: Option<&'s Known<'s>>,
    /// What the files hold that nothing was compiled of.
    pub(crate) texts: &'s Texts,
    tests: TestCode<'s>,
    pub(crate) documents: Vec<Document<'s>>,
    defined: HashMap<&'s str, Defined<'s>>,
    pub(crate) symbols: HashMap<&'s str, Symbol<'s>>,
    /// The types that derive clap's traits, by the trait.
    derives: BTreeMap<&'static str, BTreeSet<&'s str>>,
}

/// The file at the top of a repository that tells its entry points.
pub(crate) const RULES: &str = "callers.toml";

/// Why a commit got no index.
#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    /// What the indexer wrote does not read.
    #[error(transparent)]
    Scip(#[from] NotScip),
    /// Git did not give the files.
    #[error(transparent)]
    Git(#[from] RunError),
    /// The entry points do not read.
    #[error("`{RULES}` does not read: {}: {}", .0.to_string().lines().next().unwrap_or_default(), .0.message())]
    Rules(#[from] TomlError),
    /// They are not held at once.
    #[error("its code, its pages and their settings take more than {} MB", MOST_TEXT >> 20)]
    TooMuch,
}

impl Refuses for BuildError {}

impl Rules {
    /// Those of the commit of `files`; the usual ones where it has none.
    pub(crate) fn at(files: &Files<'_>) -> Result<Rules, BuildError> {
        let texts = files.texts_within([RULES], MOST_TEXT)?;
        Rules::among(&texts.ok_or(BuildError::TooMuch)?)
    }

    /// Those of the commit of `files`. Where `others` wrote it and they do not read, the usual ones, and that they do not.
    pub(crate) fn or_usual(
        files: &Files<'_>,
        others: bool,
    ) -> Result<(Rules, Option<String>), BuildError> {
        match Rules::at(files) {
            // The error quotes the file.
            Err(BuildError::Rules(_)) if others => Ok((
                Rules::default(),
                Some(format!("Its {RULES} does not read.")),
            )),
            rules => Ok((rules?, None)),
        }
    }

    /// Those that `texts` of a commit hold, each by its path; the usual ones where they hold none.
    fn among(texts: &Texts) -> Result<Rules, BuildError> {
        let rules = texts.get(RULES).map(|rules| toml::from_str::<Rules>(rules));
        let rules = rules.transpose()?.map(Rules::with_usual);
        Ok(rules.unwrap_or_default())
    }
}

impl Index {
    /// The index of `commit` in `clone`, where `scip` is what the indexer wrote of it. Its `callers.toml` tells the
    /// entry points; without one they are each `main` and each command that clap reads.
    pub fn of(
        clone: &Path,
        commit: Sha,
        scip: &[u8],
        runner: &dyn CommandRunner,
    ) -> Result<Index, BuildError> {
        Index::of_documents(clone, commit, scip::documents(scip)?, runner)
    }

    /// The index of `commit` in `clone`, where `documents` are the names in its files.
    pub(crate) fn of_documents(
        clone: &Path,
        commit: Sha,
        documents: Vec<Document<'_>>,
        runner: &dyn CommandRunner,
    ) -> Result<Index, BuildError> {
        let held = Files {
            clone,
            commit: &commit,
            runner,
        };
        let is_script = |document: &Document<'_>| script::is_script(document.file);
        let scripts = documents.iter().any(is_script);
        let paths = if scripts { held.paths()? } else { Vec::new() };
        let beside = paths.iter().map(String::as_str);
        let files = documents
            .iter()
            .map(|document| document.file)
            .chain([RULES])
            .chain(beside.filter(|path| loaded::tells(path)));
        let texts = held.texts_within(files, MOST_TEXT)?;
        let texts = texts.ok_or(BuildError::TooMuch)?;
        let rules = Rules::among(&texts)?;
        // An index without a file was read from code too.
        let others = !scripts || !documents.iter().all(is_script);
        let test_files = TestFiles::of(&rules);
        let code = Code::of(documents, None, &texts, &test_files);
        let items = Items::of(&code).with_entries(&rules);
        let mut index = Index::new(commit, items.items);
        index.test_files = test_files;
        let gaps = [
            (
                scripts,
                "In JavaScript and TypeScript a call is missing where nothing says the type of what is called.",
            ),
            (
                others,
                "Many calls are missing: the code was read, not compiled.",
            ),
        ];
        index.gaps = gaps
            .into_iter()
            .filter(|(there, _)| *there)
            .map(|(_, gap)| gap.to_owned())
            .collect();
        Ok(index)
    }

    /// The index of `commit` in `clone`, where `compiled` are the facts of its crates.
    pub fn of_compiled(
        clone: &Path,
        commit: Sha,
        compiled: &Compiled,
        runner: &dyn CommandRunner,
    ) -> Result<Index, BuildError> {
        let at = commit.clone();
        let files = Files {
            clone,
            commit: &at,
            runner,
        };
        let (rules, unruled) = Rules::or_usual(&files, compiled.others)?;
        let crates = Crates::of(&compiled.facts, &compiled.packages);
        let joined = Joined::of(&compiled.facts, &crates);
        let known = Known::of(compiled, &crates);
        let texts = Texts::default();
        let test_files = TestFiles::of(&rules);
        let code = Code::of(joined.documents(), Some(&known), &texts, &test_files);
        let items = Items::of(&code).with_entries(&rules);
        let served = items.served();
        let mut index = Index::new(commit, items.items);
        index
            .items
            .extend(compiled.left_out().into_iter().map(|(item, test)| Item {
                name: item.name.clone(),
                at: Place {
                    file: item.file.clone(),
                    line: item.line,
                },
                first: item.first,
                last: item.last,
                what: What::Function,
                test,
                entry: None,
                off: true,
                tested: false,
                callers: Vec::new(),
                parts: None,
            }));
        let named = Elsewhere::of(compiled, &files, &test_files)?;
        let lints = Lints::of(compiled, &crates, (&index.items, &served), &named, &rules);
        index.lints = Some(lints);
        index.outside = Some(compiled.outside.clone());
        index.test_files = test_files;
        index.shapes = Some(compiled.shapes());
        let facts = compiled.facts.values().flatten();
        index.files = Some(
            facts
                .flat_map(|facts| facts.files.iter().cloned())
                .collect(),
        );
        index.gaps.extend(compiled.written.first().map(|name| {
            format!(
                "The calls of what a build script writes are missing, such as those of `{name}`."
            )
        }));
        let missing = [
            (Part::Tests, &compiled.no_tests, true),
            (Part::Code, &compiled.unread, true),
            // The list is of the tests of what was read, and those of another workspace are none of them.
            (Part::Code, &compiled.apart, false),
            // No test run starts what stands beside.
            (Part::Beside, &compiled.beside, false),
        ];
        let mut lacks = index.gaps.clone();
        for (part, places, holds_tests) in missing {
            let told = part.told(places);
            // A test in what was not read may reach anything.
            if holds_tests {
                lacks.extend(told.iter().cloned());
            }
            index.gaps.extend(told);
            for (place, why) in places {
                index.miss(part.missing(place).to_string(), why.clone());
            }
        }
        index
            .gaps
            .extend(compiled.off.iter().map(|(file, features)| {
                format!("`{file}` was not read: cargo compiles it only with {features}.")
            }));
        index.gaps.extend(compiled.unknown.iter().map(|feature| {
            format!("No package has the feature `{feature}`, which the settings turn on.")
        }));
        if let Some(why) = &compiled.unparsed {
            let what = "The files that no crate names were not read".to_owned();
            index.gaps.push(format!("{what}: {why}."));
            index.miss(what, why.clone());
        }
        let other_rust = compiled.other_rust.iter();
        index
            .gaps
            .extend(other_rust.map(|other| format!("Where code was not read: {other}.")));
        index.gaps.extend(unruled);
        let (links, spoken) = Links::of(&compiled.facts, &crates);
        let code = index.files.iter().flatten().cloned().collect();
        let mut tests = Tests::of(links, &spoken, &compiled.builds, code, &files)?;
        tests.lacks.extend(lacks);
        let left_out = compiled.left_out().into_iter().filter(|(_, test)| *test);
        tests.left_out = left_out
            .map(|(item, _)| (item.file.clone(), item.name.clone()))
            .collect();
        index.tests = Some(tests);
        index.remarks = compiled.remarks();
        index.staged = compiled.staged.clone().map(Staged::InBuild);
        index.flows = index.staged.is_some().then(|| compiled.flows.clone());
        Ok(match compiled.others {
            true => index.cut(),
            false => index,
        })
    }

    /// One that knows nothing of what `commit` holds, for a repository of which none was made.
    pub fn blank(commit: Sha) -> Index {
        Index::new(commit, Vec::new())
    }

    /// That of a commit without code: every reader looked, and found nothing.
    pub(crate) fn of_no_code(commit: Sha) -> Index {
        Index {
            files: Some(BTreeSet::new()),
            lints: Some(Lints::default()),
            shapes: Some(Vec::new()),
            ..Index::new(commit, Vec::new())
        }
    }

    fn new(commit: Sha, items: Vec<Item>) -> Index {
        Index {
            commit,
            items,
            files: None,
            gaps: Vec::new(),
            unread: BTreeMap::new(),
            ignored: BTreeMap::new(),
            absent: BTreeSet::new(),
            later: false,
            outside: None,
            test_files: TestFiles::default(),
            lints: None,
            shapes: None,
            tests: None,
            remarks: None,
            flows: None,
            staged: None,
            source: Source::Run,
        }
    }
}

/// What of a package or a workspace was not read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Code,
    Tests,
    /// An example or a bench.
    Beside,
}

impl Part {
    /// How many places that are missing for one reason get a sentence each.
    const EACH: usize = 3;

    /// That it is missing at `place`, a folder or the first file of a crate.
    fn missing(self, place: &str) -> Missing<'_> {
        match self {
            Part::Code => Missing::Code(place),
            Part::Tests => Missing::Tests(place),
            Part::Beside => Missing::Beside(place),
        }
    }

    /// What is told of `places`, each with its reason: a sentence for each, or one for many that share a reason.
    fn told(self, places: &BTreeMap<String, NoPart>) -> Vec<String> {
        let mut by_reason = BTreeMap::<String, Vec<&str>>::new();
        for (place, why) in places {
            by_reason.entry(why.to_string()).or_default().push(place);
        }
        let told = by_reason.into_iter().flat_map(|(why, places)| {
            let what = match places.split_at_checked(Part::EACH) {
                Some((first, more)) if !more.is_empty() => {
                    let first: Vec<String> = first
                        .iter()
                        .map(|place| self.missing(place).named())
                        .collect();
                    let part = match self {
                        Part::Code => "code",
                        Part::Tests => "tests",
                        Part::Beside => "example or bench",
                    };
                    let (first, more) = (first.join(", "), more.len());
                    vec![format!("No {part} of {first} and {more} more was read")]
                }
                _ => places
                    .iter()
                    .map(|place| self.missing(place).to_string())
                    .collect(),
            };
            what.into_iter()
                .map(move |what| format!("{what}: {why}."))
                .collect::<Vec<_>>()
        });
        told.collect()
    }
}

impl<'s> Code<'s> {
    fn of(
        documents: Vec<Document<'s>>,
        known: Option<&'s Known<'s>>,
        texts: &'s Texts,
        test_files: &'s TestFiles,
    ) -> Code<'s> {
        let mut code = Code {
            known,
            texts,
            tests: TestCode::of(texts, test_files),
            documents,
            defined: HashMap::new(),
            symbols: HashMap::new(),
            derives: BTreeMap::new(),
        };
        for document in &code.documents {
            for name in document
                .names
                .iter()
                .filter(|name| !name.symbol.starts_with("local "))
            {
                if !code.symbols.contains_key(name.symbol)
                    && let Some(symbol) = Symbol::read(name.symbol)
                {
                    code.symbols.insert(name.symbol, symbol);
                }
                if let Some(lines) = &name.defines {
                    let own = Defined {
                        file: document.file,
                        lines: lines.clone(),
                        line: name.line,
                    };
                    let known = code.defined.entry(name.symbol);
                    known.or_insert_with(|| own.clone()).give_way(own);
                }
            }
        }
        for clap in ["Parser", "Subcommand"] {
            code.derives.insert(clap, code.deriving(clap));
        }
        code
    }

    fn deriving(&self, wanted: &str) -> BTreeSet<&'s str> {
        let mut found = BTreeSet::new();
        for document in &self.documents {
            let derived = document.names.iter().filter(|name| {
                name.symbol.contains(" clap_derive ")
                    && self
                        .symbols
                        .get(name.symbol)
                        .is_some_and(|symbol| symbol.name() == wanted)
            });
            for derive in derived {
                let around = document.names.iter().filter(|name| {
                    name.defines
                        .as_ref()
                        .is_some_and(|lines| lines.contains(&derive.line))
                        && self.symbols.get(name.symbol).is_some_and(Symbol::is_type)
                });
                found.extend(
                    around
                        .min_by_key(|name| self.length(name.symbol))
                        .map(|name| name.symbol),
                );
            }
        }
        found
    }

    fn length(&self, symbol: &str) -> u32 {
        self.defined.get(symbol).map_or(u32::MAX, |defined| {
            defined.lines.end() - defined.lines.start()
        })
    }

    /// The types that derive clap's `wanted`.
    pub(crate) fn derives(&self, wanted: &str) -> impl Iterator<Item = &'s str> {
        self.derives.get(wanted).into_iter().flatten().copied()
    }

    /// Whether `symbol` is defined in what serves tests alone.
    pub(crate) fn is_test(&self, symbol: &str) -> bool {
        match self.known {
            Some(known) => known.is_test(symbol),
            None => {
                let defined = self.defined.get(symbol);
                defined
                    .is_some_and(|defined| self.tests.holds(defined.file, defined.line))
            }
        }
    }

    /// Whether all of `file` serves tests alone.
    pub(crate) fn is_test_file(&self, file: &str) -> bool {
        self.tests.is_file(file)
    }

    /// The variants of the enum `symbol`, each with its name.
    pub(crate) fn variants(&self, symbol: &str) -> Vec<(&'s str, &'s str)> {
        let mut variants: Vec<_> = self
            .symbols
            .iter()
            .filter(|(whole, variant)| {
                whole
                    .strip_prefix(symbol)
                    .is_some_and(|rest| rest.len() == variant.name().len() + 1)
                    && variant.is_type()
                    && self.defined.contains_key(*whole)
            })
            .map(|(whole, variant)| (*whole, variant.name()))
            .collect();
        variants.sort_unstable();
        variants
    }

    /// The types of the code that the definition of `symbol` names.
    pub(crate) fn types_in(&self, symbol: &str) -> impl Iterator<Item = &'s str> {
        let defined = self.defined.get(symbol);
        let document = defined.and_then(|defined| {
            self.documents
                .iter()
                .find(|document| document.file == defined.file)
        });
        let names = document.map_or(&[][..], |document| &document.names);
        names
            .iter()
            .filter(move |name| {
                name.defines.is_none()
                    && defined.is_some_and(|defined| defined.lines.contains(&name.line))
                    && self.defined.contains_key(name.symbol)
                    && self.symbols.get(name.symbol).is_some_and(Symbol::is_type)
            })
            .map(|name| name.symbol)
    }

    /// Whether `symbol` is written as `pub`.
    pub(crate) fn is_public(&self, symbol: &str) -> bool {
        match self.known {
            Some(known) => known.is_public(symbol),
            None => self.head(symbol).lines().last().is_some_and(is_public),
        }
    }

    /// The text in the tests, without its blanks.
    fn spoken(&self) -> String {
        match self.known {
            Some(known) => known.spoken.clone(),
            None => {
                let texts = self.texts.iter();
                texts
                    .filter(|(file, _)| self.tests.is_file(file))
                    .map(|(_, text)| text.split_whitespace().collect::<String>())
                    .collect()
            }
        }
    }

    /// The text of the definition of `symbol`.
    pub(crate) fn text(&self, symbol: &str) -> String {
        let Some(defined) = self.defined.get(symbol) else {
            return String::new();
        };
        let text = self.texts.get(defined.file).map_or("", String::as_str);
        let (first, last) = (
            *defined.lines.start() as usize,
            *defined.lines.end() as usize,
        );
        let lines: Vec<&str> = text
            .lines()
            .skip(first - 1)
            .take(last + 1 - first)
            .collect();
        lines.join("\n")
    }

    /// The text of the definition of `symbol` down to its name, its comment and attributes included.
    pub(crate) fn head(&self, symbol: &str) -> String {
        let text = self.text(symbol);
        let lines = self
            .defined
            .get(symbol)
            .map_or(0, |defined| defined.line + 1 - defined.lines.start());
        text.lines()
            .take(lines as usize)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The text that the constant `symbol` holds.
    fn literal(&self, symbol: &str) -> Option<String> {
        if let Some(known) = self.known {
            return known.text(symbol).map(str::to_owned);
        }
        Some(
            self.text(symbol)
                .split_once("= \"")?
                .1
                .split_once('"')?
                .0
                .to_owned(),
        )
    }
}

/// A type by its package and its bare name, as an `impl` tells it.
type Type<'s> = (&'s str, &'s str);

/// The packages that others use.
#[derive(Default)]
struct Uses<'s> {
    /// Those that the code of each package uses outside its tests.
    code: BTreeMap<&'s str, BTreeSet<&'s str>>,
    /// Those that a test of another package uses.
    tests: BTreeSet<&'s str>,
}

/// The items of a file, each with its first and last line: of two that begin on one line the inner one comes last.
struct Within(Vec<(u32, u32, u32)>);

impl Within {
    /// The innermost item on `line`.
    fn innermost(&self, line: u32) -> Option<u32> {
        let before = self.0.partition_point(|(first, ..)| *first <= line);
        let mut around = self.0.iter().take(before).rev();
        around
            .find(|(_, last, _)| *last >= line)
            .map(|(.., item)| *item)
    }
}

/// The items of an index in the making.
pub(crate) struct Items<'c, 's> {
    pub(crate) code: &'c Code<'s>,
    pub(crate) items: Vec<Item>,
    /// The symbol of each item.
    symbols: Vec<&'s str>,
    by_symbol: HashMap<&'s str, u32>,
    /// The items that name a type, each with the line.
    mentions: HashMap<Type<'s>, Vec<(u32, u32)>>,
    /// The items that call a function of another repository, by its package and name.
    outside: Vec<(u32, Type<'s>)>,
}

impl<'c, 's> Items<'c, 's> {
    fn of(code: &'c Code<'s>) -> Items<'c, 's> {
        let mut defined: Vec<_> = code
            .defined
            .iter()
            .filter(|(symbol, defined)| {
                // What stands at the top of a script runs as it is loaded.
                let runs = |symbol: &Symbol<'_>| {
                    symbol.is_module() && script::is_script(defined.file)
                };
                code.symbols.get(*symbol).is_some_and(|symbol| {
                    symbol.runs() || symbol.is_whole_type() || runs(symbol)
                })
            })
            .collect();
        defined.sort_unstable_by_key(|(symbol, defined)| {
            (defined.file, *defined.lines.start(), **symbol)
        });
        let mut items = Items {
            code,
            items: Vec::with_capacity(defined.len()),
            symbols: Vec::with_capacity(defined.len()),
            by_symbol: HashMap::with_capacity(defined.len()),
            mentions: HashMap::new(),
            outside: Vec::new(),
        };
        for ((symbol, defined), number) in defined.into_iter().zip(0..) {
            items.by_symbol.insert(symbol, number);
            items.symbols.push(symbol);
            items.items.push(Item {
                name: code
                    .symbols
                    .get(symbol)
                    .map(Symbol::shown)
                    .unwrap_or_default(),
                at: Place {
                    file: defined.file.to_owned(),
                    line: defined.line,
                },
                first: *defined.lines.start(),
                last: *defined.lines.end(),
                what: code
                    .symbols
                    .get(symbol)
                    .map_or(What::Function, Symbol::what),
                test: code.is_test(symbol),
                entry: None,
                off: false,
                tested: false,
                callers: Vec::new(),
                parts: None,
            });
        }
        items.join_calls();
        items.join_parts();
        items.join_traits();
        items
    }

    pub(crate) fn symbol(&self, item: u32) -> Option<&'c Symbol<'s>> {
        self.code.symbols.get(self.symbols.get(item as usize)?)
    }

    /// Notes that `by` calls `item`, once for each line: of two calls one may go.
    fn call(&mut self, item: u32, by: u32, line: u32, how: How) {
        if item != by
            && let Some(item) = self.items.get_mut(item as usize)
            && !item
                .callers
                .iter()
                .any(|known| (known.by, known.line, known.how) == (by, line, how))
        {
            item.callers.push(Call { by, line, how });
        }
    }

    /// The items that `document` holds.
    fn within(&self, document: &Document<'s>) -> Within {
        let code = self.code;
        let mut within: Vec<(u32, u32, u32)> = document
            .names
            .iter()
            .filter_map(|name| {
                let lines = name.defines.as_ref()?;
                let known = code.defined.get(name.symbol)?;
                if is_build_script(document.file) && !is_build_script(known.file) {
                    return None;
                }
                Some((
                    *lines.start(),
                    *lines.end(),
                    *self.by_symbol.get(name.symbol)?,
                ))
            })
            .collect();
        // Of two that begin on one line the inner one comes last.
        within
            .sort_unstable_by_key(|(first, last, item)| (*first, Reverse(*last), *item));
        Within(within)
    }

    /// Gives each type its variants and fields, with the items whose code names them.
    fn join_parts(&mut self) {
        let code = self.code;
        let all = || {
            let documents = code.documents.iter();
            documents.flat_map(|document| {
                document.parts.iter().map(move |part| (document, part))
            })
        };
        let mut places: HashMap<(&str, &str), (usize, usize)> = HashMap::new();
        for (_, part) in all() {
            let Some(kind) = part.defines else {
                continue;
            };
            let number = self.by_symbol.get(part.of).map(|number| *number as usize);
            if let Some((number, item)) =
                number.and_then(|number| Some((number, self.items.get_mut(number)?)))
            {
                let parts = item.parts.get_or_insert_default();
                // A crate is compiled once more with its tests.
                places.entry((part.of, part.name)).or_insert_with(|| {
                    parts.push(TypePart {
                        name: part.name.to_owned(),
                        line: part.line,
                        kind,
                        users: Vec::new(),
                    });
                    (number, parts.len() - 1)
                });
            }
        }
        for document in &code.documents {
            let named = document.parts.iter().filter(|part| part.defines.is_none());
            let mut named = named.peekable();
            if named.peek().is_none() {
                continue;
            }
            let within = self.within(document);
            for part in named {
                if let Some((number, nth)) = places.get(&(part.of, part.name)).copied()
                    && let Some(by) = within.innermost(part.line)
                    && by as usize != number
                    && let Some(item) = self.items.get_mut(number)
                    && let Some(known) =
                        item.parts.as_mut().and_then(|parts| parts.get_mut(nth))
                {
                    known.users.push((by, part.line));
                }
            }
        }
        for part in self.items.iter_mut().filter_map(|item| item.parts.as_mut()) {
            part.sort_by_key(|part| part.line);
        }
    }

    /// Reads who names what.
    fn join_calls(&mut self) {
        let code = self.code;
        for document in &code.documents {
            let within = self.within(document);
            let text = code
                .texts
                .get(document.file)
                .filter(|_| script::is_script(document.file));
            let imports = text.map(|text| script::imports(text)).unwrap_or_default();
            let names = document.names.iter().filter(|name| name.defines.is_none());
            for name in names.filter(|name| !imports.contains(&name.line)) {
                let Some(symbol) = code.symbols.get(name.symbol) else {
                    continue;
                };
                let Some(by) = within.innermost(name.line) else {
                    continue;
                };
                if let Some(item) = self.by_symbol.get(name.symbol).copied() {
                    let how = match symbol.is_type() {
                        true => How::Type,
                        false => How::Named,
                    };
                    self.call(item, by, name.line, how);
                }
                if symbol.is_type() {
                    let mention = self
                        .mentions
                        .entry((symbol.package, symbol.name()))
                        .or_default();
                    mention.push((by, name.line));
                } else if symbol.runs() && !self.by_symbol.contains_key(name.symbol) {
                    self.outside.push((by, (symbol.package, symbol.name())));
                }
            }
        }
    }

    /// Joins each function of an `impl` to the trait's own one, whose callers may mean it. Where the trait is another
    /// repository's, whoever names the type may.
    fn join_traits(&mut self) {
        let mut own: HashMap<Type<'s>, Vec<u32>> = HashMap::new();
        for item in self.numbers() {
            if let Some(symbol) = self.symbol(item)
                && let Some(within) = symbol.within()
            {
                own.entry((within, symbol.name())).or_default().push(item);
            }
        }
        for item in self.numbers() {
            let Some(symbol) = self.symbol(item) else {
                continue
            };
            let Some((of, Some(implemented))) = symbol.implements() else {
                continue;
            };
            if let Some(meant) = own.get(&(implemented, symbol.name())) {
                for by in meant {
                    let line = self.items.get(*by as usize).map_or(0, |by| by.at.line);
                    self.call(item, *by, line, How::Trait);
                }
            } else if self.code.known.is_none()
                || self
                    .items
                    .get(item as usize)
                    .is_some_and(|item| item.callers.is_empty())
            {
                // The compiler knows who runs it, but for what it runs itself, as a `drop`.
                for (by, line) in self
                    .mentions
                    .get(&(symbol.package, of))
                    .cloned()
                    .unwrap_or_default()
                {
                    self.call(item, by, line, How::Type);
                }
            }
        }
    }

    fn numbers(&self) -> impl Iterator<Item = u32> + use<> {
        0..u32::try_from(self.items.len()).unwrap_or(u32::MAX)
    }

    /// Marks the entry points that `rules` tell, and those that a test starts at.
    fn with_entries(mut self, rules: &Rules) -> Self {
        let code = self.code;
        let commands = Commands::of(code);
        let mut by_type: HashMap<Type<'s>, Vec<(Vec<&str>, &str)>> = HashMap::new();
        for (symbol, words) in &commands {
            if let Some(symbol) = code.symbols.get(symbol) {
                let named = by_type.entry((symbol.package, symbol.name())).or_default();
                named.push((symbol.modules(), words.as_str()));
            }
        }
        // An `impl` tells the bare name of its type, which another module may use too.
        let words_of = |of: &Type<'s>, modules: &[&str]| match by_type.get(of)?.as_slice()
        {
            [(_, words)] => Some(*words),
            several => several
                .iter()
                .find(|(around, _)| around == modules)
                .map(|(_, words)| *words),
        };
        let names: BTreeMap<&str, HashMap<Type<'s>, String>> = rules
            .names()
            .into_iter()
            .map(|constant| (constant, self.names(constant)))
            .collect();
        let types: BTreeSet<Type<'s>> = code
            .defined
            .keys()
            .filter_map(|symbol| {
                code.symbols.get(symbol).filter(|symbol| symbol.is_type())
            })
            .map(|symbol| (symbol.package, symbol.name()))
            .collect();
        let started = self.started();
        let spoken = code.spoken();
        let mut said: HashMap<&str, bool> = HashMap::new();
        let mut entries = Vec::new();
        for item in self.numbers() {
            let (Some(symbol), Some(known)) =
                (self.symbol(item), self.items.get(item as usize))
            else {
                continue;
            };
            if known.test {
                continue;
            }
            let implements = symbol.implements();
            let of = match implements {
                Some((of, _)) => Some((symbol.package, of)),
                None => {
                    (known.what == What::Type).then(|| (symbol.package, symbol.name()))
                }
            };
            if let Some(words) = of.and_then(|of| words_of(&of, &symbol.modules()))
                && let Some(kind) = rules.command(words)
            {
                let tested = *said.entry(words).or_insert_with(|| {
                    let quoted: Vec<String> =
                        words.split(' ').map(|word| format!("\"{word}\"")).collect();
                    let quoted = quoted.join(",");
                    spoken.contains(&if quoted.contains(',') {
                        quoted
                    } else {
                        format!("[{quoted}")
                    })
                });
                let name = match words {
                    "" => self.program(item).unwrap_or(symbol.package),
                    words => words,
                };
                entries.push((item, kind, name.to_owned(), tested));
            } else if let Some((of, Some(implemented))) = implements
                && let Some((kind, constant)) = rules.implements(implemented)
                && types.contains(&(symbol.package, of))
            {
                let of = (symbol.package, of);
                let own = constant.and_then(|constant| names.get(constant)?.get(&of));
                let name = own.map_or(of.1, String::as_str).to_owned();
                entries.push((item, kind, name, started.contains(&of)));
            } else if self.is_main(item) {
                let name = self.program(item).unwrap_or(symbol.package).to_owned();
                entries.push((item, Kind::Command, name, true));
            }
        }
        for (item, (package, name)) in &self.outside {
            if let Some(kind) = rules.calls(package, name)
                && let Some(known) = self.items.get(*item as usize)
                && !known.test
            {
                let tested = known.callers.iter().any(|call| self.is_test(call.by));
                entries.push((*item, kind, known.name.clone(), tested));
            }
        }
        for (item, kind, name, tested) in entries {
            self.enters(item, kind, name, tested);
        }
        self.cut_above_entries();
        let doors = Doors {
            items: &self,
            spoken: &spoken,
            rules,
        };
        let mut doors = doors.all();
        let page = Page {
            items: &self,
            spoken: &spoken,
        };
        // A page that is loaded is told as that, though it has effects of its own.
        doors.extend(Loaded { items: &self }.doors());
        doors.extend(page.doors());
        for Door {
            item,
            kind,
            name,
            tested,
        } in doors
        {
            self.enters(item, kind, name, tested);
        }
        self
    }

    /// Marks an entry point, where the item is none yet.
    fn enters(&mut self, item: u32, kind: Kind, name: String, tested: bool) {
        if let Some(item) = self.items.get_mut(item as usize)
            && item.entry.is_none()
        {
            item.entry = Some((kind, name));
            item.tested = tested;
        }
    }

    /// The program that holds `item`, as cargo names it; none for code of a library. Where the code was read, not compiled,
    /// the folder in which cargo looks for programs tells it.
    pub(crate) fn program(&self, item: u32) -> Option<&str> {
        if let Some(known) = self.code.known {
            return known.program(self.symbols.get(item as usize)?);
        }
        let file = &self.items.get(item as usize)?.at.file;
        let (_, below) = file.split_once("src/bin/")?;
        below.split(['/', '.']).next()
    }

    /// Whether a program begins at the item.
    fn is_main(&self, item: u32) -> bool {
        let known = self.items.get(item as usize);
        self.symbol(item)
            .is_some_and(|symbol| symbol.shown() == "main")
            && known.is_some_and(|known| !known.test && !is_build_script(&known.at.file))
    }

    /// The functions outside the tests, each with its symbol.
    pub(crate) fn functions(&self) -> impl Iterator<Item = (u32, &'s str)> {
        self.numbers().filter_map(|number| {
            let symbol = *self.symbols.get(number as usize)?;
            let item = self.items.get(number as usize)?;
            (!item.test && self.symbol(number)?.is_function()).then_some((number, symbol))
        })
    }

    /// The function of this repository that `symbol` names.
    pub(crate) fn function(&self, symbol: &str) -> Option<u32> {
        let number = *self.by_symbol.get(symbol)?;
        self.symbol(number)?.is_function().then_some(number)
    }

    /// The innermost function around the line `line` of `file`.
    pub(crate) fn around(&self, file: &str, line: u32) -> Option<u32> {
        let holds = self.functions().filter_map(|(number, _)| {
            let item = self.items.get(number as usize)?;
            (item.at.file == file && (item.first..=item.last).contains(&line))
                .then_some((item.first, number))
        });
        holds.max().map(|(_, number)| number)
    }

    /// The innermost item around the line `line` of `file`.
    pub(crate) fn innermost(&self, file: &str, line: u32) -> Option<u32> {
        let holds = self.numbers().zip(&self.items).filter(|(_, item)| {
            item.at.file == file && (item.first..=item.last).contains(&line)
        });
        let inner = holds.max_by_key(|(_, item)| (item.first, Reverse(item.last)));
        inner.map(|(number, _)| number)
    }

    /// The item of what stands at the top of the script `file`.
    pub(crate) fn module(&self, file: &str) -> Option<u32> {
        self.numbers().zip(&self.items).find_map(|(number, item)| {
            (item.at.file == file && self.symbol(number)?.is_module()).then_some(number)
        })
    }

    /// The item `name` of `file` that stands in no other but its module.
    pub(crate) fn named(&self, file: &str, name: &str) -> Option<u32> {
        let module = self.items.get(self.module(file)? as usize)?;
        let whole = format!("{}::{name}", module.name);
        self.numbers().zip(&self.items).find_map(|(number, item)| {
            (item.at.file == file && item.name == whole).then_some(number)
        })
    }

    /// The functions `method` of each class of a script that is named `class`.
    pub(crate) fn of_class(
        &self,
        class: &str,
        method: &str,
    ) -> impl Iterator<Item = u32> {
        let ends = format!("::{class}::{method}");
        self.numbers()
            .zip(&self.items)
            .filter(move |(_, item)| {
                script::is_script(&item.at.file)
                    && !item.test
                    && item.name.ends_with(&ends)
            })
            .map(|(number, _)| number)
    }

    /// Whether the repository defines a type or a trait of the name `name`.
    pub(crate) fn defines(&self, name: &str) -> bool {
        self.numbers()
            .filter_map(|number| self.symbol(number))
            .any(|symbol| symbol.is_type() && symbol.name() == name)
    }

    /// Whether a test names the item, or whoever names it.
    pub(crate) fn is_tested(&self, item: u32) -> bool {
        let callers = |item: u32| {
            self.items
                .get(item as usize)
                .map_or(&[][..], |item| &item.callers)
        };
        let named = |item: u32| callers(item).iter().any(|call| self.is_test(call.by));
        named(item) || callers(item).iter().any(|call| named(call.by))
    }

    /// The packages that hold a program of the repository, or that one of these uses, and those that others use in their
    /// tests alone.
    pub(crate) fn used_packages(&self) -> BTreeSet<&'s str> {
        let uses = self.uses(|_| true);
        let mut used = self.serving(&uses.code);
        let elsewhere: BTreeSet<&str> = uses.code.into_values().flatten().collect();
        used.extend(
            uses.tests
                .into_iter()
                .filter(|package| !elsewhere.contains(package)),
        );
        used
    }

    /// Which items stand in a package that holds a program of the repository, or that one of these uses. A call by a trait
    /// counts for none: it may mean another type, and so leads to the stand-ins of tests.
    fn served(&self) -> Vec<bool> {
        let serving = self.serving(&self.uses(|how| how != How::Trait).code);
        let served = self.numbers().map(|number| {
            self.symbol(number)
                .is_some_and(|symbol| serving.contains(symbol.package))
        });
        served.collect()
    }

    /// The packages that hold a program, and those that they use by `uses`, themselves or through others.
    fn serving(&self, uses: &BTreeMap<&'s str, BTreeSet<&'s str>>) -> BTreeSet<&'s str> {
        let programs = self.numbers().filter(|number| self.is_main(*number));
        let mut open: Vec<&'s str> = programs
            .filter_map(|number| Some(self.symbol(number)?.package))
            .collect();
        let mut serving = BTreeSet::new();
        while let Some(package) = open.pop() {
            if serving.insert(package) {
                open.extend(uses.get(package).into_iter().flatten());
            }
        }
        serving
    }

    /// The packages that others use, by the calls whose form `counts`.
    fn uses(&self, counts: impl Fn(How) -> bool) -> Uses<'s> {
        let package = |item: u32| self.symbol(item).map(|symbol| symbol.package);
        let mut uses = Uses::default();
        for (number, item) in self.numbers().zip(&self.items) {
            for call in item.callers.iter().filter(|call| counts(call.how)) {
                if let (Some(of), Some(by)) = (package(number), package(call.by))
                    && of != by
                {
                    match self.is_test(call.by) {
                        true => uses.tests.insert(of),
                        false => uses.code.entry(by).or_default().insert(of),
                    };
                }
            }
        }
        uses
    }

    fn is_test(&self, item: u32) -> bool {
        self.items.get(item as usize).is_some_and(|item| item.test)
    }

    /// Takes out what hands every entry point on: the trait's own function, and the command that holds the others.
    fn cut_above_entries(&mut self) {
        let entries: Vec<bool> =
            self.items.iter().map(|item| item.entry.is_some()).collect();
        let commands: BTreeSet<Type<'s>> = self
            .code
            .derives("Subcommand")
            .filter_map(|symbol| self.code.symbols.get(symbol))
            .map(|symbol| (symbol.package, symbol.name()))
            .collect();
        let hands_on: Vec<bool> = self
            .numbers()
            .map(|item| {
                self.symbol(item).is_some_and(|symbol| {
                    let of = symbol.implements().map_or(symbol.name(), |(of, _)| of);
                    commands.contains(&(symbol.package, of))
                })
            })
            .collect();
        for (item, entry) in self.items.iter_mut().zip(entries) {
            if entry {
                item.callers.retain(|call| {
                    call.how != How::Trait
                        && !hands_on.get(call.by as usize).copied().unwrap_or_default()
                });
            }
        }
    }

    /// What each type calls itself by its constant `wanted`, or by that of a type which it is joined to in an `impl`.
    fn names(&self, wanted: &str) -> HashMap<Type<'s>, String> {
        let mut names = HashMap::new();
        for (symbol, of) in self.of_impls() {
            let named = self.code.symbols.get(symbol).map(Symbol::name);
            if symbol.ends_with('.')
                && named == Some(wanted)
                && let Some(name) = self.code.literal(symbol)
            {
                names.insert(of, name);
            }
        }
        let joined: Vec<_> = self
            .of_impls()
            .filter(|(symbol, of)| symbol.ends_with('#') && !names.contains_key(of))
            .flat_map(|(symbol, of)| {
                self.code.types_in(symbol).map(move |other| (of, other))
            })
            .collect();
        for (of, other) in joined {
            if let Some(other) = self.code.symbols.get(other)
                && let Some(name) = names.get(&(other.package, other.name())).cloned()
            {
                names.entry(of).or_insert(name);
            }
        }
        names
    }

    /// What the code defines in an `impl`, each with the type.
    fn of_impls(&self) -> impl Iterator<Item = (&'s str, Type<'s>)> {
        self.code.defined.keys().filter_map(|symbol| {
            let read = self.code.symbols.get(symbol)?;
            Some((*symbol, (read.package, read.implements()?.0)))
        })
    }

    /// The types that a test names, or whose functions it calls.
    fn started(&self) -> BTreeSet<Type<'s>> {
        let named = self
            .mentions
            .iter()
            .filter(|(_, by)| by.iter().any(|(by, _)| self.is_test(*by)));
        let mut started: BTreeSet<Type<'s>> = named.map(|(of, _)| *of).collect();
        for (number, item) in self.numbers().zip(&self.items) {
            if item.callers.iter().any(|call| self.is_test(call.by))
                && let Some(symbol) = self.symbol(number)
                && let Some((of, _)) = symbol.implements()
            {
                started.insert((symbol.package, of));
            }
        }
        started
    }
}

/// Whether `file` is a package's build script, or a module of that name.
fn is_build_script(file: &str) -> bool {
    file == "build.rs" || file.ends_with("/build.rs")
}
