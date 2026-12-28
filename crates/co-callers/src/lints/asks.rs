//! The loops that start a program, or ask a network or a database, once for each item and wait for each.

use super::packages::{
    Asking,
    Packages,
};
use crate::{
    facts::{
        Crates,
        Target,
        crate_of,
        last,
    },
    symbol::Symbol,
    testcode::TestCode,
};
use co_facts::{
    Facts,
    Find,
    How,
    Item,
    Kind,
    Use,
};
use std::collections::{
    BTreeMap,
    HashMap,
    VecDeque,
};

/// The lint of the loops that ask.
pub const IN_LOOP: &str = "ask-in-loop";
/// The name of a find that tells of a loop which nobody could judge: whether the package that it calls asks is not known.
pub const NOT_KNOWN: &str = "ask-not-known";
/// The name of the lint for a program that is started by itself.
const START: &str = "program-start";
/// What starts a program in the standard library.
const STARTS: [&str; 3] = [
    "std::process::Command::output",
    "std::process::Command::spawn",
    "std::process::Command::status",
];
/// The functions of a repository that ask each time they run, themselves or through another one. One that asks behind a
/// condition may have the answer already.
pub(crate) struct Asks<'f> {
    crates: &'f BTreeMap<Target, Vec<Facts>>,
    known: &'f Crates<'f>,
    packages: Packages<'f>,
    /// Those that ask.
    asking: Ways,
    /// Those that call a package of which nobody knows whether it asks.
    may_ask: Ways,
}

/// Functions by their symbols, each with its next step on the shortest way to a call that asks or may ask. A trait's
/// function asks by the one of an `impl`.
type Ways = HashMap<String, Next>;

/// The way from a call to one that asks, or may ask.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Way {
    /// The names on it: the call's own, and behind it those through which it asks.
    names: Vec<String>,
    /// The path of the call at its end.
    end: String,
}

impl Way {
    /// Through what the call asks, in a clause; nothing where it asks itself.
    fn through(&self) -> String {
        match self.names.get(1..) {
            None | Some([]) => String::new(),
            Some(names) => format!(", which asks through `{}`", names.join("` > `")),
        }
    }
}

/// The next step on the way to what asks.
enum Next {
    /// The function that has this symbol.
    By(String),
    /// The call that asks, by its path.
    Asks(String),
}

/// The type and the name at the end of `path`.
fn called(path: &str) -> String {
    let name = last(path);
    let of = path
        .strip_suffix(name)
        .map(|of| last(of.trim_end_matches("::")));
    of.filter(|of| !of.is_empty())
        .map_or_else(|| name.to_owned(), |of| format!("{of}::{name}"))
}

impl<'f> Asks<'f> {
    pub(crate) fn of(
        crates: &'f BTreeMap<Target, Vec<Facts>>,
        known: &'f Crates<'f>,
        packages: Packages<'f>,
    ) -> Asks<'f> {
        let mut asks = Asks {
            crates,
            known,
            packages,
            asking: Ways::new(),
            may_ask: Ways::new(),
        };
        asks.asking = asks.ways_to(Asking::Asks);
        asks.may_ask = asks.ways_to(Asking::NotKnown);
        asks
    }

    /// The functions that call what is `wanted`, themselves or through another one.
    fn ways_to(&self, wanted: Asking) -> Ways {
        let mut ways = Ways::new();
        // Whoever calls a function, by that one's symbol.
        let mut callers: HashMap<String, Vec<String>> = HashMap::new();
        let mut next = VecDeque::new();
        for (number, target, facts, item) in self.functions() {
            let own = target.symbol(item);
            // The trait's function asks where one of its `impl`s does: who calls that one may mean this.
            if let Some(of) = item.implements.and_then(|of| facts.path(of))
                && let Some(of) = self.known.symbol(number, of, How::Trait)
            {
                callers.entry(own.clone()).or_default().push(of);
            }
            let calls = item.uses.iter().filter(|used| used.how != How::Held);
            for used in calls.filter(|used| used.sure) {
                let Some(path) = facts.path(used.path) else {
                    continue;
                };
                if self.packages.asking(path) == wanted {
                    next.push_back((own.clone(), Next::Asks(path.to_owned())));
                } else if let Some(symbol) = self.known.symbol(number, path, used.how) {
                    callers.entry(symbol).or_default().push(own.clone());
                }
            }
        }
        while let Some((one, by)) = next.pop_front() {
            if ways.contains_key(&one) {
                continue;
            }
            let callers = callers.get(&one).into_iter().flatten();
            next.extend(callers.map(|caller| (caller.clone(), Next::By(one.clone()))));
            ways.insert(one, by);
        }
        ways
    }

    /// The functions of the program, each with the number of its crate.
    fn functions(
        &self,
    ) -> impl Iterator<Item = (usize, &'f Target, &'f Facts, &'f Item)> + use<'f> {
        self.crates
            .iter()
            .enumerate()
            .flat_map(|(number, (target, compiled))| {
                compiled.iter().flat_map(move |facts| {
                    let functions = facts.items.iter().filter(|item| {
                        item.kind == Kind::Function
                            && !facts.with_tests
                            && !TestCode::is_beside(&item.file)
                    });
                    functions.map(move |item| (number, target, facts, item))
                })
            })
    }

    /// The way from `used`, in the crate `number`, to a call that is `wanted`; none where it does not lead to one.
    fn way(
        &self,
        (number, facts): (usize, &Facts),
        used: &Use,
        wanted: Asking,
    ) -> Option<Way> {
        let ways = match wanted {
            Asking::NotKnown => &self.may_ask,
            Asking::Asks | Asking::Nobody => &self.asking,
        };
        let path = facts.path(used.path)?;
        let mut names = vec![last(path).to_owned()];
        if self.packages.asking(path) == wanted {
            let end = path.to_owned();
            return Some(Way { names, end });
        }
        let symbol = self.known.symbol(number, path, used.how)?;
        let mut next = ways.get(&symbol)?;
        while let Next::By(one) = next {
            let name = Symbol::read(one).map_or("", |symbol| symbol.name());
            // A trait's function and its `impl`'s have one name.
            if names.last().is_some_and(|last| last != name) {
                names.push(name.to_owned());
            }
            next = ways.get(one)?;
        }
        let Next::Asks(end) = next else {
            return None;
        };
        names.push(called(end));
        Some(Way {
            names,
            end: end.clone(),
        })
    }

    /// The places of the program where the standard library starts another one.
    pub(crate) fn starts(&self) -> Vec<Find> {
        let mut finds = Vec::new();
        for (_, _, facts, item) in self.functions() {
            let function = facts.path(item.path).map_or("", last);
            let used = item.uses.iter().filter(|used| used.how != How::Held);
            let starts = used
                .filter_map(|used| Some((used.line, facts.path(used.path)?)))
                .filter(|(_, path)| STARTS.contains(path));
            finds.extend(starts.map(|(line, path)| Find {
                file: item.file.clone(),
                line,
                lint: START.to_owned(),
                key: format!("{function}::{}", last(path)),
                says: format!("`{function}` starts a program by `{}`", called(path)),
            }));
        }
        // A crate is compiled once more with its own tests.
        finds.sort_unstable();
        finds.dedup();
        finds
    }

    /// The loops of the program, each at the first of its asks; then, by [`NOT_KNOWN`], each package in a file that a loop
    /// without an ask calls and of which nobody knows whether it asks.
    pub(crate) fn in_loops(&self) -> Vec<Find> {
        let mut finds = Vec::new();
        let mut unknown: BTreeMap<(&str, String), Find> = BTreeMap::new();
        for (number, _, facts, item) in self.functions() {
            let loops = item.loops.iter();
            for find in
                loops.filter_map(|calls| self.judged((number, facts), item, calls))
            {
                if find.lint == NOT_KNOWN {
                    let package = find.key.clone();
                    unknown.entry((&item.file, package)).or_insert(find);
                } else {
                    finds.push(find);
                }
            }
        }
        // A crate is compiled once more with its own tests.
        finds.sort_unstable();
        finds.dedup();
        finds.extend(unknown.into_values());
        finds
    }

    /// What a loop of `item` with these `calls` asks once for each of its items, or may ask; nothing where it asks nobody.
    fn judged(&self, at: (usize, &'f Facts), item: &Item, calls: &[Use]) -> Option<Find> {
        let first = |wanted: Asking| {
            let ways = calls
                .iter()
                .filter_map(|used| Some((used.line, self.way(at, used, wanted)?)));
            ways.min()
        };
        let find = |line, lint: &str, key, says| Find {
            file: item.file.clone(),
            line,
            lint: lint.to_owned(),
            key,
            says,
        };
        if let Some((line, way)) = first(Asking::Asks) {
            let function = at.1.path(item.path).map_or("", last);
            let name = way.names.first().map_or("", String::as_str);
            let says = format!(
                "a loop in `{function}` calls `{name}` once for each item{}",
                way.through()
            );
            return Some(find(line, IN_LOOP, format!("{function}::{name}"), says));
        }
        let (line, way) = first(Asking::NotKnown)?;
        let package = crate_of(&way.end).to_owned();
        let says = format!("`{}` of `{package}`", last(&way.end));
        Some(find(line, NOT_KNOWN, package, says))
    }
}
