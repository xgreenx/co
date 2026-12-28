//! The loops that start a program, or ask a network or a database, once for each item and wait for each.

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

/// The lint's name.
const LINT: &str = "ask-in-loop";
/// The name of the lint for a program that is started by itself.
const START: &str = "program-start";
/// What opens a connection to another machine in the standard library.
const CONNECTS: &str = "std::net::tcp::TcpStream::connect";
/// What starts a program in the standard library.
const STARTS: [&str; 3] = [
    "std::process::Command::output",
    "std::process::Command::spawn",
    "std::process::Command::status",
];
/// The calls of other crates that ask, by how the crate's name begins.
const CRATES: [(&str, &[&str]); 10] = [
    (
        "alloy",
        &[
            "call",
            "call_raw",
            "get_receipt",
            "register",
            "request",
            "send",
            "watch",
        ],
    ),
    ("hyper", &["request", "send_request"]),
    (
        "postgres",
        &[
            "batch_execute",
            "execute",
            "query",
            "query_one",
            "query_opt",
        ],
    ),
    ("redis", &["exec", "exec_async", "query", "query_async"]),
    ("reqwest", &["execute", "send"]),
    (
        "sqlx",
        &[
            "execute",
            "execute_many",
            "fetch",
            "fetch_all",
            "fetch_many",
            "fetch_one",
            "fetch_optional",
        ],
    ),
    ("tokio", &["connect", "output", "spawn", "status"]),
    (
        "tokio_postgres",
        &[
            "batch_execute",
            "execute",
            "query",
            "query_one",
            "query_opt",
        ],
    ),
    ("tonic", &["server_streaming", "unary"]),
    ("ureq", &["call", "send", "send_json"]),
];

/// The functions of a repository that ask each time they run, themselves or through another one. One that asks behind a
/// condition may have the answer already.
pub(crate) struct Asks<'f> {
    crates: &'f BTreeMap<Target, Vec<Facts>>,
    known: &'f Crates<'f>,
    /// Those that ask, by their symbols, each with its next step on the shortest way. A trait's function asks by the one
    /// of an `impl`.
    asking: HashMap<String, Next>,
}

/// The next step on the way to what asks.
enum Next {
    /// The function that has this symbol.
    By(String),
    /// The call that asks, by its type and its name: `Command::status`.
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

/// Whether the call of `path` asks by itself.
fn asks_itself(path: &str) -> bool {
    let of = crate_of(path);
    let name = last(path);
    // Tokio's `spawn` starts a task, and its command a program. A socket of this machine asks nobody elsewhere.
    let asks_nobody = of == "tokio"
        && (!path.contains("process") && !path.contains("net")
            || path.contains("::Unix"));
    path == CONNECTS
        || STARTS.contains(&path)
        || !asks_nobody
            && CRATES
                .iter()
                .any(|(begins, names)| of.starts_with(begins) && names.contains(&name))
}

impl<'f> Asks<'f> {
    pub(crate) fn of(
        crates: &'f BTreeMap<Target, Vec<Facts>>,
        known: &'f Crates<'f>,
    ) -> Asks<'f> {
        let mut asks = Asks {
            crates,
            known,
            asking: HashMap::new(),
        };
        // Whoever calls a function, by that one's symbol.
        let mut callers: HashMap<String, Vec<String>> = HashMap::new();
        let mut next = VecDeque::new();
        for (number, target, facts, item) in asks.functions() {
            let own = target.symbol(item);
            // The trait's function asks where one of its `impl`s does: who calls that one may mean this.
            if let Some(of) = item.implements.and_then(|of| facts.path(of))
                && let Some(of) = known.symbol(number, of, How::Trait)
            {
                callers.entry(own.clone()).or_default().push(of);
            }
            let calls = item.uses.iter().filter(|used| used.how != How::Held);
            for used in calls.filter(|used| used.sure) {
                let Some(path) = facts.path(used.path) else {
                    continue;
                };
                if asks_itself(path) {
                    next.push_back((own.clone(), Next::Asks(called(path))));
                } else if let Some(symbol) = known.symbol(number, path, used.how) {
                    callers.entry(symbol).or_default().push(own.clone());
                }
            }
        }
        while let Some((one, by)) = next.pop_front() {
            if asks.asking.contains_key(&one) {
                continue;
            }
            let callers = callers.get(&one).into_iter().flatten();
            next.extend(callers.map(|caller| (caller.clone(), Next::By(one.clone()))));
            asks.asking.insert(one, by);
        }
        asks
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

    /// The names on the way from `used`, in the crate `number`, to what asks; none where it does not.
    fn way(&self, number: usize, facts: &Facts, used: &Use) -> Option<Vec<String>> {
        let path = facts.path(used.path)?;
        let mut way = vec![last(path).to_owned()];
        if asks_itself(path) {
            return Some(way);
        }
        let symbol = self.known.symbol(number, path, used.how)?;
        let mut next = self.asking.get(&symbol)?;
        while let Next::By(one) = next {
            let name = Symbol::read(one).map_or("", |symbol| symbol.name());
            // A trait's function and its `impl`'s have one name.
            if way.last().is_some_and(|last| last != name) {
                way.push(name.to_owned());
            }
            next = self.asking.get(one)?;
        }
        if let Next::Asks(call) = next {
            way.push(call.clone());
        }
        Some(way)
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

    /// The loops of the program, each at the first of its asks.
    pub(crate) fn in_loops(&self) -> Vec<Find> {
        let mut finds = Vec::new();
        for (number, _, facts, item) in self.functions() {
            let function = facts.path(item.path).map_or("", last);
            for calls in &item.loops {
                let asks = calls
                    .iter()
                    .filter_map(|used| Some((used.line, self.way(number, facts, used)?)));
                let Some((line, way)) = asks.min() else {
                    continue;
                };
                let through = match way.get(1..) {
                    None | Some([]) => String::new(),
                    Some(through) => {
                        format!(", which asks through `{}`", through.join("` > `"))
                    }
                };
                let name = way.first().map_or("", String::as_str);
                finds.push(Find {
                    file: item.file.clone(),
                    line,
                    lint: LINT.to_owned(),
                    key: format!("{function}::{name}"),
                    says: format!("a loop in `{function}` calls `{name}` once for each item{through}"),
                });
            }
        }
        // A crate is compiled once more with its own tests.
        finds.sort_unstable();
        finds.dedup();
        finds
    }
}
