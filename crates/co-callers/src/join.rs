//! The compiler's lists and the source joined: what an indexer would write of the same code.

use crate::{
    Place,
    lists::{
        self,
        Body,
        List,
    },
    scip::{
        Document,
        Occurrence,
    },
    source::{
        Defined,
        Impl,
        Meant,
        Source,
        Target,
    },
    texts::Texts,
};
use std::{
    cell::RefCell,
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    iter,
    ops::RangeInclusive,
    slice,
};

/// The names of each file, in the form of an indexer's.
#[derive(Debug, Default)]
pub(crate) struct Joined {
    files: BTreeMap<String, BTreeSet<Name>>,
    /// The functions and constants that no list holds, by their file and line: they are compiled for another system or
    /// under a feature that is off.
    pub(crate) not_compiled: BTreeSet<(String, u32)>,
    /// What is missing from it, a sentence each.
    pub(crate) gaps: Vec<String>,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Name {
    line: u32,
    symbol: String,
    defines: Option<(u32, u32)>,
    sure: bool,
}

impl Joined {
    /// The code of `crates`, each with the lists of it: one, or a second one with its own tests.
    pub(crate) fn of(
        crates: &[(Target, Vec<List<'_>>)],
        packages: &BTreeMap<String, String>,
        texts: &Texts,
    ) -> Joined {
        let mut code = Crates {
            targets: crates.iter().map(|(target, _)| target).collect(),
            sources: crates
                .iter()
                .map(|(target, _)| Source::of(target, texts))
                .collect(),
            packages,
            impls: HashMap::new(),
            known: RefCell::new(HashMap::new()),
        };
        code.join_impls();
        let mut joined = Joined::default();
        let compilers = crates
            .iter()
            .flat_map(|(_, lists)| lists)
            .map(|list| list.compiler);
        let untried: BTreeSet<&str> = compilers
            .filter(|compiler| *compiler != lists::TRIED)
            .collect();
        joined.gaps.extend(untried.into_iter().map(|compiler| {
            format!("Calls may be missing: nobody has tried how the compiler {compiler} writes them.")
        }));
        let mut held = Vec::new();
        // What a build script writes stands in no file of the repository.
        let mut nowhere = BTreeSet::new();
        for (number, (_, lists)) in crates.iter().enumerate() {
            let bodies: BTreeSet<&Body<'_>> =
                lists.iter().flat_map(|list| &list.bodies).collect();
            let mut inner = Vec::new();
            let mut named: HashMap<&str, Holder> = HashMap::new();
            for body in bodies {
                match code.holder(number, body) {
                    Some(holder) => {
                        named.insert(body.name, holder.clone());
                        held.push((number, holder, body));
                    }
                    None => inner.push(body),
                }
            }
            for body in inner {
                // A closure or constant in what a package's macro adds belongs to the function around it.
                let mut around =
                    iter::successors(code.around(number, body.name), |name| {
                        code.around(number, name)
                    });
                let holder = around.find_map(|name| named.get(name).cloned());
                match holder.or_else(|| code.of_macro(body)) {
                    Some(holder) => {
                        named.insert(body.name, holder.clone());
                        held.push((number, holder, body));
                    }
                    None if body.calls.is_empty() && body.types.is_empty() => {}
                    None => {
                        nowhere.insert(body.name);
                    }
                }
            }
        }
        joined.gaps.extend(nowhere.first().map(|name| match nowhere.len() {
            1 => format!("The calls of `{name}` are missing: its place is in no item."),
            count => {
                format!("The calls of {count} functions are missing, such as `{name}`: their places are in no item.")
            }
        }));
        // A macro has made names above, so what was looked up before them may be wrong.
        code.known.take();
        let lowered: HashSet<&str> = held
            .iter()
            .map(|(_, holder, _)| holder.symbol.as_str())
            .collect();
        for source in &code.sources {
            joined.take_source(source, &lowered);
        }
        for (number, source) in code.sources.iter().enumerate() {
            joined.join_written(&code, number, source);
        }
        for (number, holder, body) in &held {
            joined.join_body(&code, *number, holder, body);
        }
        joined
    }

    /// The names of each file, as an indexer's file gives them.
    pub(crate) fn documents(&self) -> Vec<Document<'_>> {
        let files = self.files.iter().map(|(file, names)| Document {
            file,
            names: names
                .iter()
                .map(|name| Occurrence {
                    line: name.line,
                    // The compiler's lists tell none.
                    column: 0,
                    symbol: &name.symbol,
                    defines: name.defines.map(|(first, last)| first..=last),
                    sure: name.sure,
                })
                .collect(),
        });
        files.collect()
    }

    fn name(&mut self, at: &Place, symbol: String, sure: bool) {
        self.files.entry(at.file.clone()).or_default().insert(Name {
            line: at.line,
            symbol,
            defines: None,
            sure,
        });
    }

    fn take_source(&mut self, source: &Source, lowered: &HashSet<&str>) {
        for item in &source.defined {
            self.files
                .entry(item.at.file.clone())
                .or_default()
                .insert(Name {
                    line: item.at.line,
                    symbol: item.symbol.clone(),
                    defines: Some((*item.lines.start(), *item.lines.end())),
                    sure: true,
                });
            if item.body && !lowered.contains(item.symbol.as_str()) {
                self.not_compiled
                    .insert((item.at.file.clone(), item.at.line));
            }
        }
        let unread = source.unread.iter();
        self.gaps
            .extend(unread.map(|(file, why)| format!("`{file}` was not read: {why}.")));
    }

    /// Joins the paths that the source alone tells of.
    fn join_written(&mut self, code: &Crates<'_>, number: usize, source: &Source) {
        for made in &source.made {
            let derived = code
                .sources
                .iter()
                .filter_map(|source| source.derived.get(&made.by));
            for name in derived
                .flatten()
                .filter(|name| CLAP.contains(&name.as_str()))
            {
                for at in &made.types {
                    self.name(at, derive_of(name), true);
                }
            }
        }
        for written in &source.written {
            if let [first, .., last] = written.path.as_slice()
                && first == "derive"
            {
                if CLAP.contains(&last.as_str()) {
                    self.name(&written.at, derive_of(last), true);
                }
                continue;
            }
            let meant = code
                .items(number, &written.module, &written.path)
                .into_iter();
            // A bare name in a pattern may be a new one, which a function or a macro only shares its name with.
            for symbol in meant.filter(|symbol| {
                symbol.ends_with('!') == written.called && !symbol.ends_with("().")
            }) {
                self.name(&written.at, symbol, true);
            }
        }
    }

    /// Joins what a body names. What stands in a macro's text has the place of the function that called it.
    fn join_body(
        &mut self,
        code: &Crates<'_>,
        number: usize,
        holder: &Holder,
        body: &Body<'_>,
    ) {
        let within = |at: lists::At<'_>| {
            at.file == holder.at.file && holder.lines.contains(&at.line)
        };
        let place = |at: lists::At<'_>| match within(at) {
            true => Place {
                file: at.file.to_owned(),
                line: at.line,
            },
            false => holder.at.clone(),
        };
        for (name, at) in &body.types {
            for (symbol, sure) in code.of_type(number, name) {
                self.name(&place(*at), symbol, sure);
            }
        }
        for (name, at) in &body.calls {
            for (symbol, sure) in code.called(number, name) {
                self.name(&place(*at), symbol, sure);
            }
            if !within(*at)
                && let Some(expanded) = code.sources.iter().find_map(|source| {
                    source.innermost(*at, |item| item.symbol.ends_with('!'))
                })
            {
                self.name(&holder.at, expanded.symbol.clone(), true);
            }
        }
    }
}

/// The traits of clap by whose derives a command is known.
const CLAP: [&str; 2] = ["Parser", "Subcommand"];

/// The symbol of clap's derive for `name`.
fn derive_of(name: &str) -> String {
    format!("rust-analyzer cargo clap_derive . {name}!")
}

/// The name of what the code `name` stands in.
fn outer(name: &str) -> Option<&str> {
    let ends = plain(name)
        .filter(|(at, _)| name.get(*at..).is_some_and(|rest| rest.starts_with("::")));
    name.get(..ends.last()?.0)
}

/// The item that a body belongs to.
#[derive(Clone, Debug)]
struct Holder {
    symbol: String,
    at: Place,
    lines: RangeInclusive<u32>,
}

impl From<&Defined> for Holder {
    fn from(item: &Defined) -> Holder {
        Holder {
            symbol: item.symbol.clone(),
            at: item.at.clone(),
            lines: item.lines.clone(),
        }
    }
}

impl Source {
    /// The smallest item that `fits` and holds the place `at`.
    fn innermost(
        &self,
        at: lists::At<'_>,
        fits: impl Fn(&Defined) -> bool,
    ) -> Option<&Defined> {
        let around = self.defined.iter().filter(|item| {
            item.at.file == at.file && item.lines.contains(&at.line) && fits(item)
        });
        around.min_by_key(|item| item.lines.end() - item.lines.start())
    }
}

/// A name as the compiler writes it.
#[derive(Debug, PartialEq, Eq)]
enum Written {
    /// A path from the crate, or from another one's name.
    Path(Vec<String>),
    /// A trait's item on a type.
    Of(OnType),
    /// An item in the `impl` that begins at a place.
    At(String, u32, String),
}

/// A trait's item on a type, by the path of each.
#[derive(Debug, PartialEq, Eq)]
struct OnType {
    /// The type; empty for one without a path.
    of: Vec<String>,
    /// The trait; empty for a type's own item.
    implemented: Vec<String>,
    /// What the trait is generic over.
    over: Vec<Vec<String>>,
    item: String,
}

impl OnType {
    /// The `From` that an `Into` runs; none for another call.
    fn turned(&self) -> Option<OnType> {
        let (name, item) = match (self.implemented.last()?.as_str(), self.item.as_str()) {
            ("Into", "into") => ("From", "from"),
            ("TryInto", "try_into") => ("TryFrom", "try_from"),
            _ => return None,
        };
        Some(OnType {
            of: self.over.first()?.clone(),
            implemented: ["core", "convert", name].map(str::to_owned).to_vec(),
            over: vec![self.of.clone()],
            item: item.to_owned(),
        })
    }
}

impl Written {
    fn read(name: &str) -> Option<Written> {
        // `other::<impl Word>::far`: an `impl` in another module than its type's.
        // Behind a type stands what that is generic over: `Reader::<impl Read>::new`.
        let own_impl = plain(name).find_map(|(at, _)| {
            let around = segments(name.get(..at)?).pop()?;
            let inner = name.get(at..)?.strip_prefix("::<impl ")?;
            around.starts_with(char::is_lowercase).then_some(inner)
        });
        if let Some(inner) = own_impl.or_else(|| name.strip_prefix("<impl "))
            && !inner.starts_with("at ")
            && let Some((of, after)) = inner.split_at_checked(closing(inner)?)
            // `<impl Whole as Whole>::whole`: a trait's function on an argument of that kind.
            && split_as(of).is_none()
            // `read::<impl Whole>`: what a function is generic over.
            && let Some(after) = after.strip_prefix(">::")
        {
            return Some(Written::Of(OnType {
                of: type_path(of),
                implemented: Vec::new(),
                over: Vec::new(),
                item: segments(after).into_iter().next()?,
            }));
        }
        let Some(inner) = name.strip_prefix('<') else {
            let path = segments(name);
            return (!path.is_empty()).then_some(Written::Path(path));
        };
        let end = closing(inner)?;
        let (inner, after) = inner.split_at_checked(end)?;
        let item = segments(after.strip_prefix('>')?).into_iter().next()?;
        if let Some(at) = inner.strip_prefix("impl at ") {
            let at = lists::At::read(lists::line_of(at))?;
            return Some(Written::At(at.file.to_owned(), at.line, item));
        }
        let (of, implemented) = match split_as(inner) {
            Some((of, implemented)) => (of, implemented),
            None => (inner, ""),
        };
        let over = implemented.split_once('<').map_or("", |(_, over)| over);
        let over = over.strip_suffix('>').unwrap_or(over);
        let over = arguments(over).into_iter().map(type_path).collect();
        Some(Written::Of(OnType {
            of: type_path(of),
            implemented: segments(implemented),
            over,
            item,
        }))
    }
}

/// Where the bracket ends that `text` begins inside of.
fn closing(text: &str) -> Option<usize> {
    let mut depth = 0_u32;
    let mut before = ' ';
    for (at, letter) in text.char_indices() {
        match letter {
            '<' | '{' | '(' | '[' => depth += 1,
            '>' if before != '-' && depth == 0 => return Some(at),
            '>' if before == '-' => {}
            '>' | '}' | ')' | ']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        before = letter;
    }
    None
}

/// Each letter of `text` that stands in no brackets, with its place.
fn plain(text: &str) -> impl Iterator<Item = (usize, char)> {
    let mut depth = 0_u32;
    let mut before = ' ';
    text.char_indices().filter(move |(_, letter)| {
        let mut closes = false;
        match letter {
            '<' | '{' | '(' | '[' => depth += 1,
            '>' if before == '-' => {}
            '>' | '}' | ')' | ']' => {
                depth = depth.saturating_sub(1);
                closes = true;
            }
            _ => {}
        }
        before = *letter;
        depth == 0 && !closes
    })
}

/// `<type> as <trait>` in its two parts.
fn split_as(text: &str) -> Option<(&str, &str)> {
    let (at, _) = plain(text)
        .find(|(at, _)| text.get(*at..).is_some_and(|rest| rest.starts_with(" as ")))?;
    Some((text.get(..at)?, text.get(at + " as ".len()..)?))
}

/// What a list of arguments holds, one each.
fn arguments(text: &str) -> Vec<&str> {
    let mut from = 0;
    let mut parts = Vec::new();
    for (at, _) in plain(text).filter(|(_, letter)| *letter == ',') {
        parts.extend(text.get(from..at));
        from = at + 1;
    }
    parts.extend(text.get(from..));
    parts
        .into_iter()
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect()
}

/// The names of a path, without what each is generic over and without closures.
fn segments(path: &str) -> Vec<String> {
    let names: String = plain(path).map(|(_, letter)| letter).collect();
    let names = names.split("::").map(str::trim);
    names
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The path of a type, behind its borrows; empty for one that has none.
fn type_path(of: &str) -> Vec<String> {
    let mut of = of.trim();
    loop {
        let shorter = of.trim_start_matches('&').trim_start();
        let shorter = match shorter.strip_prefix('\'') {
            Some(lifetime) => lifetime.split_once(' ').map_or("", |(_, rest)| rest),
            None => shorter,
        };
        let shorter = shorter.strip_prefix("mut ").unwrap_or(shorter);
        if shorter == of {
            break;
        }
        of = shorter;
    }
    let begins = of.starts_with(|first: char| first.is_alphabetic() || first == '_');
    let word = |word: &str| of.starts_with(word);
    match begins && !word("dyn ") && !word("impl ") && !word("fn(") {
        true => segments(of),
        false => Vec::new(),
    }
}

/// What a path leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Found {
    /// A module of a crate.
    Module(usize, Vec<String>),
    /// An item, by its symbol.
    Item(String),
}

/// A path as it was looked up: in which crate and module, and its names.
type Asked = (usize, Vec<String>, Vec<String>);

/// What one lookup has been through.
#[derive(Default)]
struct Seen {
    /// The paths, which ends a circle of `use …::*`.
    asked: HashSet<Asked>,
    /// Each `use` and other name that it is inside of, by its crate, module, name and number there; the name of a
    /// `use …::*` is `*`. `use cup::cup` leads to itself by a path that grows.
    inside: HashSet<(usize, Vec<String>, String, usize)>,
}

/// The crates of a repository.
struct Crates<'c> {
    targets: Vec<&'c Target>,
    sources: Vec<Source>,
    /// The package of each crate that is another repository's, by the crate's name.
    packages: &'c BTreeMap<String, String>,
    /// The `impl`s of each type and trait, by its symbol: the crate and the number there.
    impls: HashMap<String, Vec<(usize, usize)>>,
    known: RefCell<HashMap<Asked, Vec<Found>>>,
}

impl Crates<'_> {
    /// Finds the type of each `impl`.
    fn join_impls(&mut self) {
        let mut joined: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        for (number, source) in self.sources.iter().enumerate() {
            for (at, one) in source.impls.iter().enumerate() {
                let of = one
                    .of
                    .as_ref()
                    .map(|of| self.items(number, &one.module, of))
                    .unwrap_or_default();
                for symbol in of {
                    joined.entry(symbol).or_default().push((number, at));
                }
            }
        }
        self.impls = joined;
        self.known.take();
    }

    fn all_impls(&self) -> impl Iterator<Item = &Impl> {
        self.sources.iter().flat_map(|source| &source.impls)
    }

    fn impls_of(&self, symbol: &str) -> impl Iterator<Item = &Impl> {
        let places = self.impls.get(symbol).into_iter().flatten();
        places.filter_map(|(number, at)| self.sources.get(*number)?.impls.get(*at))
    }

    /// The items that `path` names in the module `module` of the crate `number`.
    fn items(&self, number: usize, module: &[String], path: &[String]) -> Vec<String> {
        let found = self.find(number, module, path);
        let items = found.into_iter().filter_map(|found| match found {
            Found::Item(symbol) => Some(symbol),
            Found::Module(..) => None,
        });
        items.collect()
    }

    fn find(&self, number: usize, module: &[String], path: &[String]) -> Vec<Found> {
        let asked = (number, module.to_vec(), path.to_vec());
        if let Some(known) = self.known.borrow().get(&asked) {
            return known.clone();
        }
        let mut found = Vec::new();
        self.follow(asked.clone(), &mut Seen::default(), &mut found);
        self.known.borrow_mut().insert(asked, found.clone());
        found
    }

    /// Goes on along a path.
    fn follow(&self, asked: Asked, seen: &mut Seen, found: &mut Vec<Found>) {
        if !seen.asked.insert(asked.clone()) {
            return;
        }
        let (number, module, path) = asked;
        let Some((first, rest)) = path.split_first() else {
            return found.push(Found::Module(number, module));
        };
        let above = match first.as_str() {
            "crate" => Some(Vec::new()),
            "self" => Some(module.clone()),
            "super" => Some(
                module
                    .split_last()
                    .map(|(_, above)| above.to_vec())
                    .unwrap_or_default(),
            ),
            _ => None,
        };
        if let Some(above) = above {
            return self.follow((number, above, rest.to_vec()), seen, found);
        }
        let known = found.len();
        let here = self
            .sources
            .get(number)
            .and_then(|source| source.modules.get(&module));
        let names = here.and_then(|here| here.names.get(first));
        for (at, meant) in names.into_iter().flatten().enumerate() {
            match meant {
                Meant::Module => {
                    let inner = [&module[..], slice::from_ref(first)].concat();
                    self.follow((number, inner, rest.to_vec()), seen, found);
                }
                Meant::Item(symbol) => self.member(symbol, rest, found),
                Meant::Other(other) => {
                    // `use name;` and `use name::{self}` mean the crate of that name, not themselves.
                    if other.first() == Some(first)
                        && let Some(library) = self.library(first)
                    {
                        let more = other.iter().skip(1).chain(rest).cloned().collect();
                        self.follow((library, Vec::new(), more), seen, found);
                    } else {
                        let own = (number, module.clone(), first.clone(), at);
                        self.follow_use(own, [&other[..], rest].concat(), seen, found);
                    }
                }
            }
        }
        let outside = names.is_none() && !rest.is_empty() && self.is_outside(first);
        if found.len() > known || outside {
            return;
        }
        for (at, glob) in here.into_iter().flat_map(|here| &here.globs).enumerate() {
            let own = (number, module.clone(), "*".to_owned(), at);
            self.follow_use(own, [&glob[..], &path[..]].concat(), seen, found);
        }
        if found.len() == known
            && let Some(library) = self.library(first)
        {
            self.follow((library, Vec::new(), rest.to_vec()), seen, found);
        }
    }

    /// Goes on along the path that the `use` or other name `own` leads to, unless the lookup is inside of it.
    fn follow_use(
        &self,
        own: (usize, Vec<String>, String, usize),
        path: Vec<String>,
        seen: &mut Seen,
        found: &mut Vec<Found>,
    ) {
        if seen.inside.insert(own.clone()) {
            self.follow((own.0, own.1.clone(), path), seen, found);
            seen.inside.remove(&own);
        }
    }

    /// Whether `name` is the crate of another repository.
    fn is_outside(&self, name: &str) -> bool {
        lists::STANDARD.contains(&name)
            || self.packages.contains_key(name) && self.library(name).is_none()
    }

    /// The library of the repository that code names `name`.
    fn library(&self, name: &str) -> Option<usize> {
        self.targets
            .iter()
            .position(|target| target.library && target.name == name)
    }

    /// Adds what `rest` names below the item `symbol`.
    fn member(&self, symbol: &str, rest: &[String], found: &mut Vec<Found>) {
        let Some(name) = rest.first() else {
            return found.push(Found::Item(symbol.to_owned()));
        };
        let known = found.len();
        for one in self.impls_of(symbol) {
            found.extend(one.items.get(name).cloned().map(Found::Item));
        }
        if found.len() == known {
            // A variant, or a name in a function's own body: the item stands for it.
            found.push(Found::Item(symbol.to_owned()));
        }
    }

    /// The items of a type's name in a list, each with whether it is sure.
    fn of_type(&self, number: usize, name: &str) -> Vec<(String, bool)> {
        let path = segments(name);
        let types = |symbols: Vec<String>| {
            symbols.into_iter().filter(|symbol| symbol.ends_with('#'))
        };
        let found: Vec<String> = types(self.items(number, &[], &path)).collect();
        if !found.is_empty() {
            return found.into_iter().map(|symbol| (symbol, true)).collect();
        }
        types(self.by_word(number, &path))
            .map(|symbol| (symbol, false))
            .collect()
    }

    /// The items that a list's call names, each with whether it is sure.
    fn called(&self, number: usize, name: &str) -> Vec<(String, bool)> {
        let sure = |symbols: Vec<String>| {
            symbols.into_iter().map(|symbol| (symbol, true)).collect()
        };
        match Written::read(name) {
            None => Vec::new(),
            Some(Written::At(file, line, item)) => {
                let of_impl = |one: &&Defined| {
                    one.at.file == file
                        && one.at.line >= line
                        && one.symbol.contains("impl#")
                        && last(&one.symbol) == item
                };
                let items = self
                    .sources
                    .get(number)
                    .into_iter()
                    .flat_map(|source| &source.defined);
                let first = items.filter(of_impl).min_by_key(|one| one.at.line);
                sure(first.map(|one| one.symbol.clone()).into_iter().collect())
            }
            Some(Written::Of(call)) => self.on_type(number, &call),
            Some(Written::Path(path)) => {
                let found = self.items(number, &[], &path);
                if !found.is_empty() {
                    return sure(found);
                }
                // Cargo names no package for the standard library.
                let standard = path
                    .first()
                    .filter(|first| lists::STANDARD.contains(&first.as_str()));
                if let ([first, .., last], None) =
                    (path.as_slice(), self.here(number, path.first()))
                    && let Some(package) = self.packages.get(first).or(standard)
                {
                    return vec![(
                        format!("rust-analyzer cargo {package} . {last}()."),
                        true,
                    )];
                }
                let by_word = self.by_word(number, &path).into_iter();
                by_word.map(|symbol| (symbol, false)).collect()
            }
        }
    }

    /// The crate of ours that a path begins in: the one that `first` names, or else `number` where `first` is a name of
    /// its own.
    fn here(&self, number: usize, first: Option<&String>) -> Option<usize> {
        let first = first?;
        let source = self.sources.get(number)?;
        let own = source
            .modules
            .get(&[][..])
            .is_some_and(|root| root.names.contains_key(first));
        if own {
            Some(number)
        } else {
            self.library(first)
        }
    }

    /// Each item whose last name is that of `path`, in the crate that the path begins in.
    fn by_word(&self, number: usize, path: &[String]) -> Vec<String> {
        let (Some(name), Some(here)) = (path.last(), self.here(number, path.first()))
        else {
            return Vec::new();
        };
        let items = self
            .sources
            .get(here)
            .into_iter()
            .flat_map(|source| &source.defined);
        let named = items.filter(|one| last(&one.symbol) == name);
        named.map(|one| one.symbol.clone()).collect()
    }

    /// The items that a call of a trait's means, each with whether it is sure: the type's own one, or else the trait's, for
    /// which each type's may stand.
    fn on_type(&self, number: usize, call: &OnType) -> Vec<(String, bool)> {
        if let Some(turned) = call.turned() {
            return self.on_type(number, &turned);
        }
        let OnType {
            of,
            implemented,
            over,
            item,
        } = call;
        let sure = |symbols: Vec<String>| {
            symbols.into_iter().map(|symbol| (symbol, true)).collect()
        };
        let Some(name) = implemented.last() else {
            return sure(self.items(
                number,
                &[],
                &[&of[..], slice::from_ref(item)].concat(),
            ));
        };
        let fits = |one: &&Impl| {
            one.implemented
                .as_ref()
                .is_some_and(|(implemented, _)| implemented == name)
        };
        let types = self.items(number, &[], of);
        let mut on: Vec<&Impl> = types
            .iter()
            .flat_map(|of| self.impls_of(of))
            .filter(fits)
            .collect();
        if on.is_empty() && !of.is_empty() && types.is_empty() {
            // The type is another repository's.
            let same = |one: &&Impl| {
                one.of.as_ref().and_then(|written| written.last()) == of.last()
            };
            on = self.all_impls().filter(fits).filter(same).collect();
        }
        // Of several, those for what the trait is generic over here; by itself that is the type.
        let over: Vec<&str> = match over.as_slice() {
            [] => vec![of.last().map_or("", String::as_str)],
            over => over
                .iter()
                .map(|over| self.bare_type(number, over))
                .collect(),
        };
        on.retain(|one| {
            let own = one
                .of
                .as_ref()
                .and_then(|of| of.last())
                .map_or("", String::as_str);
            let written: Vec<&str> =
                match one.implemented.as_ref().map(|(_, over)| over.as_slice()) {
                    None | Some([]) => vec![own],
                    Some(over) => over.iter().map(String::as_str).collect(),
                };
            let mut pairs = written.iter().zip(&over);
            pairs.all(|(one, other)| one == other || one.is_empty() || other.is_empty())
        });
        let own: Vec<String> = on
            .iter()
            .filter_map(|one| one.items.get(item).cloned())
            .collect();
        if !own.is_empty() {
            let known = own.len() == 1 || !over.contains(&"");
            return own.into_iter().map(|symbol| (symbol, known)).collect();
        }
        let of_trait = self.items(
            number,
            &[],
            &[&implemented[..], slice::from_ref(item)].concat(),
        );
        // A trait of ours that one type alone has means that one, by whatever name the type goes.
        if let (false, [one]) = (
            of_trait.is_empty(),
            self.all_impls().filter(fits).collect::<Vec<_>>().as_slice(),
        ) && let Some(own) = one.items.get(item)
        {
            return vec![(own.clone(), true)];
        }
        sure(of_trait)
    }

    /// The bare name of a type that a trait is generic over; empty for a parameter of the code around the call.
    fn bare_type<'p>(&self, number: usize, path: &'p [String]) -> &'p str {
        match path {
            [one]
                if one.starts_with(char::is_uppercase)
                    && self.items(number, &[], path).is_empty() =>
            {
                ""
            }
            path => path.last().map_or("", String::as_str),
        }
    }

    /// The macro of any crate here in whose text `body` stands.
    fn of_macro(&self, body: &Body<'_>) -> Option<Holder> {
        let mut sources = self.sources.iter();
        let own = sources.find_map(|source| {
            source.innermost(body.at, |item| item.symbol.ends_with('!'))
        })?;
        Some(own.into())
    }

    /// The function that the code `name` of the crate `number` stands in. A module may have the name of a function
    /// beside it, and what it holds is not the function's.
    fn around<'n>(&self, number: usize, name: &'n str) -> Option<&'n str> {
        let around = outer(name)?;
        let unnamed = name
            .get(around.len()..)
            .is_some_and(|rest| rest.starts_with("::{"));
        let source = self.sources.get(number)?;
        // A method's path holds its type's place too, a module's only names.
        let path = segments(around);
        let module = path.join("::") == around && source.modules.contains_key(&path);
        (unnamed || !module).then_some(around)
    }

    /// The item that `body` of the crate `number` belongs to.
    fn holder(&mut self, number: usize, body: &Body<'_>) -> Option<Holder> {
        let source = self.sources.get(number)?;
        if let Some(item) = source.innermost(body.at, |item| item.body) {
            return Some(item.into());
        }
        let path: Vec<String> = match body.name.starts_with('<') {
            true => Vec::new(),
            // A closure belongs to what it stands in.
            false => segments(
                body.name
                    .split_once("::{")
                    .map_or(body.name, |(before, _)| before),
            ),
        };
        let Some((name, module)) = path.split_last() else {
            // What a type derives.
            return source.innermost(body.at, |_| true).map(Holder::from);
        };
        let own = self.items(number, module, slice::from_ref(name));
        let source = self.sources.get_mut(number)?;
        if let Some(item) = source
            .defined
            .iter()
            .find(|item| item.body && own.contains(&item.symbol))
        {
            return Some(item.into());
        }
        // A macro made it: it stands where the macro is called.
        let made = source
            .made
            .iter()
            .find(|made| made.module == module && made.words.contains(name));
        if let Some(made) = made {
            let modules: String =
                module.iter().map(|module| format!("{module}/")).collect();
            let target = self.targets.get(number)?;
            let ends = if body.is_function { "()." } else { "." };
            let symbol = format!(
                "rust-analyzer cargo {} {} {modules}{name}{ends}",
                target.package, target.name
            );
            let item = Defined {
                symbol: symbol.clone(),
                at: made.at.clone(),
                lines: made.lines.clone(),
                body: true,
            };
            let holder = Holder::from(&item);
            source.defined.push(item);
            let names = &mut source.modules.entry(module.to_vec()).or_default().names;
            names
                .entry(name.clone())
                .or_default()
                .push(Meant::Item(symbol));
            self.known.take();
            return Some(holder);
        }
        source.innermost(body.at, |_| true).map(Holder::from)
    }
}

/// The last name in a symbol.
fn last(symbol: &str) -> &str {
    let symbol = symbol.trim_end_matches(['(', ')', '.', '#', '!']);
    symbol
        .rsplit(['/', '#', ']', ' ', '`'])
        .next()
        .unwrap_or(symbol)
}
