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
};
use co_facts::{
    Facts,
    Find,
    How,
    Item,
    Kind,
    LoopCall,
    Use,
};
use std::collections::{
    BTreeMap,
    BTreeSet,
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
pub(crate) const STARTS: [&str; 3] = [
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
    /// Those that send a write, whatever stands before it.
    sending: Ways,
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

/// A crate of the program with its facts.
#[derive(Clone, Copy)]
struct Place<'f> {
    /// Its number among them.
    number: usize,
    target: &'f Target,
    facts: &'f Facts,
}

/// A call of a loop, by what it does for one item.
struct Step<'c> {
    call: &'c LoopCall,
    asks: bool,
    sends: bool,
}

impl Step<'_> {
    /// Whether it asks for what `later`, which ends below it, sends: it writes nothing itself, and both are given one variable
    /// of the turn.
    fn looks_before(&self, later: &Step<'_>) -> bool {
        self.asks
            && !self.sends
            && later.sends
            && self
                .call
                .given
                .iter()
                .any(|of| later.call.given.contains(of))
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
            sending: Ways::new(),
            may_ask: Ways::new(),
        };
        asks.asking = asks.ways_to(Asking::Asks);
        asks.sending = asks.ways_to(Asking::Sends);
        asks.may_ask = asks.ways_to(Asking::NotKnown);
        asks
    }

    /// The functions that call what is `wanted`, themselves or through another one.
    fn ways_to(&self, wanted: Asking) -> Ways {
        let mut ways = Ways::new();
        // Whoever calls a function, by that one's symbol.
        let mut callers: HashMap<String, Vec<String>> = HashMap::new();
        let mut next = VecDeque::new();
        for (at, item) in self.functions() {
            let Place {
                number,
                target,
                facts,
            } = at;
            let own = target.symbol(item);
            // The trait's function asks where one of its `impl`s does: who calls that one may mean this.
            if let Some(of) = item.implements.and_then(|of| facts.path(of))
                && let Some(of) = self.known.symbol(number, of, How::Trait)
            {
                callers.entry(own.clone()).or_default().push(of);
            }
            // Who may send has looked whether to.
            let is_meant =
                |used: &&Use| used.called && (used.sure || wanted == Asking::Sends);
            for used in item.uses.iter().filter(is_meant) {
                let Some(path) = facts.path(used.path) else {
                    continue;
                };
                if self.asking(at, used) == Some(wanted) {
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

    /// What the call `used` at `at` itself asks; none where it only hands a value to another crate, which may run this.
    fn asking(&self, at: Place<'_>, used: &Use) -> Option<Asking> {
        let path = at.facts.path(used.path)?;
        (used.how != How::Through)
            .then(|| self.packages.asking(path, &at.target.workspace))
    }

    /// The functions of the program, each with its crate.
    fn functions(&self) -> impl Iterator<Item = (Place<'f>, &'f Item)> + use<'f> {
        self.crates
            .iter()
            .enumerate()
            .flat_map(|(number, (target, compiled))| {
                compiled.iter().flat_map(move |facts| {
                    let functions = facts.items.iter().filter(|item| {
                        item.kind == Kind::Function && target.serves(facts)
                    });
                    let at = Place {
                        number,
                        target,
                        facts,
                    };
                    functions.map(move |item| (at, item))
                })
            })
    }

    /// The way from the call `used` at `at` to one that is `wanted`; none where it does not lead to one.
    fn way(&self, at: Place<'_>, used: &Use, wanted: Asking) -> Option<Way> {
        let ways = match wanted {
            Asking::NotKnown => &self.may_ask,
            Asking::Sends => &self.sending,
            Asking::Asks | Asking::Nobody => &self.asking,
        };
        let path = at.facts.path(used.path)?;
        let mut names = vec![last(path).to_owned()];
        if self.asking(at, used) == Some(wanted) {
            let end = path.to_owned();
            return Some(Way { names, end });
        }
        let symbol = self.known.symbol(at.number, path, used.how)?;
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
        for (Place { facts, .. }, item) in self.functions() {
            let function = facts.path(item.path).map_or("", last);
            let used = item.uses.iter().filter(|used| used.called);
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
        for (at, item) in self.functions() {
            let loops = item.loops.iter();
            for find in loops.filter_map(|calls| self.judged(at, item, calls)) {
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

    /// Those of a loop's `calls` that could ask for all items at once. A read of an item that the turn then sends has to
    /// stand right before that, so neither of the two is among them, though the one that sends may read what it did. A call
    /// that reads and sends by itself is, unless such a read stands above it; one that takes what the turn before gave is not.
    fn at_once<'c>(&self, at: Place<'_>, calls: &'c [LoopCall]) -> Vec<&'c Use> {
        let leads = |call: &LoopCall, to| self.way(at, &call.calls, to).is_some();
        let steps: Vec<Step<'_>> = calls
            .iter()
            .map(|call| Step {
                call,
                asks: leads(call, Asking::Asks),
                sends: leads(call, Asking::Sends),
            })
            .collect();
        let mut in_turn = BTreeSet::new();
        for (look, step) in steps.iter().enumerate() {
            let mut below = steps.iter().enumerate().skip(look + 1);
            let sends = below.find(|(_, later)| step.looks_before(later));
            in_turn.extend(sends.into_iter().flat_map(|(sends, _)| [look, sends]));
        }
        let steps = steps.iter().enumerate();
        let left = steps
            .filter(|(number, step)| !step.call.carried && !in_turn.contains(number));
        left.map(|(_, step)| &step.call.calls).collect()
    }

    /// What a loop of `item` with these `calls` asks once for each of its items, or may ask; nothing where it asks nobody.
    fn judged(&self, at: Place<'_>, item: &Item, calls: &[LoopCall]) -> Option<Find> {
        let calls = self.at_once(at, calls);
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
            let function = at.facts.path(item.path).map_or("", last);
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
