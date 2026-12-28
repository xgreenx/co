//! The entry points that a program shows by itself: what it hands to a server or starts beside itself, what an attribute
//! or an `extern` opens to other programs, the options that it builds, the methods of a remote interface, and a library's
//! public functions.

use crate::{
    Kind,
    arguments::Arguments,
    build::{
        Items,
        program,
    },
    known::Known,
    lines::{
        indent,
        is_public,
    },
    scip::Occurrence,
    script,
    texts::Texts,
};
use co_core::{
    pattern,
    regex::Regex,
};
use co_facts::Opened;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    ops::RangeInclusive,
    sync::LazyLock,
};

/// The functions that take another one and run it later, by their package.
const TAKES: [(Kind, &str, &[&str]); 7] = [
    (
        Kind::Route,
        "axum",
        &[
            "any",
            "connect",
            "delete",
            "fallback",
            "from_fn",
            "from_fn_with_state",
            "get",
            "head",
            "on",
            "options",
            "patch",
            "post",
            "put",
            "trace",
        ],
    ),
    (Kind::Route, "actix-web", &["default_service", "to"]),
    (Kind::Route, "jsonrpsee", REGISTERS),
    (Kind::Route, "jsonrpsee-core", REGISTERS),
    (Kind::Route, "jsonrpsee-server", REGISTERS),
    (
        Kind::Task,
        "tokio",
        &["spawn", "spawn_blocking", "spawn_local", "spawn_on"],
    ),
    (Kind::Task, "std", &["spawn"]),
];
/// Those of a jsonrpsee module, whose first argument is the method's name.
const REGISTERS: &[&str] = &[
    "register_async_method",
    "register_blocking_method",
    "register_method",
    "register_subscription",
];
/// The words by which an entry point is known, each once.
pub(crate) struct Words<'w>(Vec<&'w str>);

impl<'w> Words<'w> {
    /// How many of them are told; the others are counted.
    const TOLD: usize = 3;

    pub(crate) fn of(all: impl IntoIterator<Item = &'w str>) -> Words<'w> {
        let mut words = Vec::new();
        for word in all {
            if !words.contains(&word) {
                words.push(word);
            }
        }
        Words(words)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Display for Words<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (told, more) = self.0.split_at(self.0.len().min(Words::TOLD));
        f.write_str(&told.join(", "))?;
        match more.len() {
            0 => Ok(()),
            more => write!(f, " and {more} more"),
        }
    }
}

/// The packages that hold clap's builder.
const CLAP: [&str; 2] = ["clap", "clap_builder"];
/// The traits by which a library hands on a message, an event or a request.
const HANDLERS: [&str; 4] = ["EventHandler", "Handler", "MessageHandler", "Service"];
/// Traits that nearly every type has. Whoever holds the type is told, and that says more than the library that calls them.
const COMMON: [&str; 24] = [
    "AsRef",
    "Borrow",
    "Clone",
    "Debug",
    "Default",
    "Deref",
    "DerefMut",
    "Deserialize",
    "Display",
    "Drop",
    "Eq",
    "Error",
    "Extend",
    "From",
    "FromIterator",
    "FromStr",
    "Hash",
    "Into",
    "Iterator",
    "Ord",
    "PartialEq",
    "PartialOrd",
    "Serialize",
    "TryFrom",
];
/// The names of axum's functions that are no method of HTTP.
const NO_METHOD: [&str; 5] = ["any", "fallback", "from_fn", "from_fn_with_state", "on"];

/// An attribute by which actix-web and its like hand a path to the function below it.
static PATH: LazyLock<Regex> = pattern!(
    r#"#\[(?:\w+::)*(get|post|put|patch|delete|head|options|trace|connect|route)\(\s*"([^"]*)""#
);
/// The same as utoipa describes it, for the function that it gives to a server.
static DESCRIBED: LazyLock<Regex> =
    pattern!(r#"#\[utoipa::path\(\s*(\w+),(?s:.*?)\bpath\s*=\s*"([^"]*)""#);
/// What opens a function to other programs and languages.
static OPENED: LazyLock<Regex> = pattern!(
    r#"(?m)^\s*(?:#\[(?:unsafe\()?(?:no_mangle|export_name|wasm_bindgen)\b|(?:pub )?(?:unsafe )?extern ")"#
);
/// The head of an `impl`: the path of its trait and the trait's name, where it has one.
static IMPL: LazyLock<Regex> = pattern!(
    r"^\s*(?:unsafe )?impl\b(?:<[^{]*?>)? (?:((?:\w+::)*)(\w+)(?:<[^{]*>)? for )?"
);
/// A trait of a remote interface: jsonrpsee makes a server's trait of it, by its name and `Server`.
static RPC: LazyLock<Regex> = pattern!(r"#\[(?:\w+::)*rpc\((?s:.*?)\btrait (\w+)");

/// A block that an `impl` opens.
struct Block<'t> {
    /// Its lines.
    lines: RangeInclusive<u32>,
    /// What each function in it is.
    kind: Kind,
    /// Its trait.
    of: Option<&'t str>,
}

impl<'t> Block<'t> {
    /// The blocks of each file whose functions another program calls: a server's of jsonrpsee and of tonic, and what
    /// wasm-bindgen exports.
    fn all(texts: &'t Texts) -> BTreeMap<&'t str, Vec<Block<'t>>> {
        let remote: BTreeSet<String> = texts
            .values()
            .flat_map(|text| RPC.captures_iter(text))
            .filter_map(|found| Some(format!("{}Server", found.get(1)?.as_str())))
            .collect();
        let blocks = texts.iter().map(|(file, text)| {
            let lines: Vec<&str> = text.lines().collect();
            let opens =
                (0..lines.len()).filter_map(|at| Block::read(&lines, at, &remote));
            (file.as_str(), opens.collect())
        });
        blocks.collect()
    }

    /// The one that opens on the line `at` of `lines`, where another program calls it.
    fn read(
        lines: &[&'t str],
        at: usize,
        remote: &BTreeSet<String>,
    ) -> Option<Block<'t>> {
        let head = lines.get(at)?;
        let found = IMPL.captures(head)?;
        let of = found.get(2).map(|of| of.as_str());
        let above = lines.iter().take(at).rev();
        let mut above = above.take_while(|line| line.trim_start().starts_with("#["));
        let kind = if of.is_some_and(|of| remote.contains(of))
            || found
                .get(1)
                .is_some_and(|path| path.as_str().ends_with("_server::"))
        {
            Kind::Route
        } else if above.any(|line| line.contains("wasm_bindgen")) {
            Kind::Export
        } else {
            return None;
        };
        let more = lines.iter().skip(at + 1);
        let more = more
            .take_while(|line| !line.starts_with('}') || indent(line) != indent(head))
            .count();
        Some(Block {
            lines: u32::try_from(at + 1).ok()?..=u32::try_from(at + 2 + more).ok()?,
            kind,
            of,
        })
    }
}

/// An entry point that the code shows by itself.
pub(crate) struct Door {
    /// The number of its item.
    pub(crate) item: u32,
    pub(crate) kind: Kind,
    /// What a person or a program knows it as.
    pub(crate) name: String,
    /// Whether a test starts there.
    pub(crate) tested: bool,
}

/// Where the entry points are looked for.
pub(crate) struct Doors<'d, 'c, 's> {
    /// The items, with who names each.
    pub(crate) items: &'d Items<'c, 's>,
    /// The text of the tests, without its blanks.
    pub(crate) spoken: &'d str,
}

impl<'s> Doors<'_, '_, 's> {
    /// Each of them; of two for one item the first holds.
    pub(crate) fn all(&self) -> Vec<Door> {
        let mut doors = match self.items.code.known {
            Some(known) => self.started(known),
            None => {
                let mut doors = self.opened();
                doors.extend(self.handed());
                doors.extend(self.built());
                doors
            }
        };
        doors.extend(self.offered());
        doors
    }

    /// The functions that an attribute, an `extern`, the block around them or their trait opens.
    fn opened(&self) -> Vec<Door> {
        let blocks = Block::all(self.items.code.texts);
        let functions = self.items.functions();
        let opened = functions.filter_map(|(number, symbol)| {
            let item = self.items.items.get(number as usize)?;
            let head = self.items.code.head(symbol);
            if let Some(found) =
                PATH.captures(&head).or_else(|| DESCRIBED.captures(&head))
            {
                let (method, path) = (found.get(1)?.as_str(), found.get(2)?.as_str());
                let name = match method {
                    "route" => path.to_owned(),
                    _ => format!("{} {path}", method.to_uppercase()),
                };
                let tested = self.speaks(path) || self.items.is_tested(number);
                return Some(Door {
                    item: number,
                    kind: Kind::Route,
                    name,
                    tested,
                });
            }
            let read = self.items.symbol(number)?;
            let block = blocks.get(item.at.file.as_str()).into_iter().flatten();
            let block = block
                .into_iter()
                .find(|block| block.lines.contains(&item.at.line));
            let (kind, name) = if OPENED.is_match(&head) {
                (Kind::Export, item.name.clone())
            } else if self.is_handler(number) {
                (Kind::Handler, item.name.clone())
            } else {
                match block? {
                    block if block.kind == Kind::Export && !is_public(&head) => {
                        return None
                    }
                    Block {
                        kind, of: Some(of), ..
                    } => (*kind, format!("{of}::{}", read.name())),
                    Block { kind, of: None, .. } => (*kind, item.name.clone()),
                }
            };
            Some(Door {
                item: number,
                kind,
                name,
                tested: self.items.is_tested(number),
            })
        });
        opened.collect()
    }

    /// The functions that something starts by what the compiler tells of the code.
    fn started(&self, known: &Known<'_>) -> Vec<Door> {
        let mut doors = Vec::new();
        let mut options: BTreeMap<u32, Vec<&str>> = BTreeMap::new();
        for (symbols, opens) in &known.starts {
            let function = symbols
                .iter()
                .find_map(|symbol| self.items.function(symbol));
            let found = function.and_then(|number| {
                let item = self.items.items.get(number as usize)?;
                (!item.test).then_some((number, item))
            });
            let Some((number, item)) = found else {
                continue;
            };
            let kind = match opens.to {
                Opened::Route => Kind::Route,
                Opened::Task => Kind::Task,
                Opened::Export => Kind::Export,
                Opened::Option => {
                    let options = options.entry(number).or_default();
                    options.extend(opens.path.as_deref());
                    continue;
                }
            };
            let path = opens.path.as_deref();
            doors.push(Door {
                item: number,
                kind,
                name: opens.name.clone().unwrap_or_else(|| item.name.clone()),
                tested: path.is_some_and(|path| self.speaks(path))
                    || self.items.is_tested(number),
            });
        }
        let functions = self.items.functions().map(|(number, _)| number);
        let handlers = functions.filter(|number| self.is_handler(*number));
        doors.extend(handlers.filter_map(|number| {
            let item = self.items.items.get(number as usize)?;
            Some(Door {
                item: number,
                kind: Kind::Handler,
                name: item.name.clone(),
                tested: self.items.is_tested(number),
            })
        }));
        doors.extend(self.with_options(options));
        doors
    }

    /// Whether another repository's code calls the function `number` by its trait.
    fn is_handler(&self, number: u32) -> bool {
        let symbol = self.items.symbol(number);
        let of = symbol.and_then(|symbol| symbol.implements()?.1);
        let item = self.items.items.get(number as usize);
        of.is_some_and(|of| {
            let there = HANDLERS.contains(&of)
                || item.is_some_and(|item| item.callers.is_empty())
                    && is_called_there(of);
            there && !self.items.defines(of)
        })
    }

    /// The functions that the code hands to a server or starts beside itself. A closure or an `async` block handed there
    /// is told by the function that holds it. No script names one of [`TAKES`], and the line of a packed one is all of it.
    fn handed(&self) -> Vec<Door> {
        let mut doors = Vec::new();
        let documents = self.items.code.documents.iter();
        for document in documents.filter(|one| !script::is_script(one.file)) {
            let Some(text) = self.items.code.texts.get(document.file) else {
                continue;
            };
            let text = Arguments::of(text);
            let mut names: Vec<(usize, &Occurrence<'s>)> = Vec::new();
            for name in &document.names {
                if let Some(symbol) = self.items.code.symbols.get(name.symbol) {
                    let places = text.named(name.line, name.column, symbol.name());
                    names.extend(places.into_iter().map(|at| (at, name)));
                }
            }
            let found = names.iter().filter_map(|(at, name)| {
                let symbol = self.items.code.symbols.get(name.symbol)?;
                let (kind, package, _) = TAKES.iter().find(|(_, package, names)| {
                    *package == symbol.package && names.contains(&symbol.name())
                })?;
                let given = text.after(at + symbol.name().len())?;
                let handed = names
                    .iter()
                    .filter(|(at, _)| {
                        given.contains(at) && text.is_outermost(&given, *at)
                    })
                    .filter_map(|(at, name)| {
                        Some((*at, self.items.function(name.symbol)?))
                    });
                let item = match handed.max_by_key(|(at, _)| *at) {
                    Some((_, item)) => item,
                    None if text.has_closure(&given) => {
                        self.items.around(document.file, name.line)?
                    }
                    None => return None,
                };
                let known = self
                    .items
                    .items
                    .get(item as usize)
                    .filter(|item| !item.test)?;
                let path = match (*kind, *package) {
                    (Kind::Route, "axum" | "actix-web") => text.path_around(*at),
                    (Kind::Route, _) => text.first(&given),
                    _ => None,
                };
                let method = (*package == "axum" && !NO_METHOD.contains(&symbol.name()))
                    .then(|| symbol.name());
                let shown = match (path, method) {
                    (Some(path), Some(method)) => {
                        format!("{} {path}", method.to_uppercase())
                    }
                    (Some(path), None) => path.to_owned(),
                    (None, _) => known.name.clone(),
                };
                Some(Door {
                    item,
                    kind: *kind,
                    name: shown,
                    tested: path.is_some_and(|path| self.speaks(path))
                        || self.items.is_tested(item),
                })
            });
            doors.extend(found);
        }
        doors
    }

    /// The functions that build options with clap's `Arg::new`, each by its program and the first of its options.
    fn built(&self) -> Vec<Door> {
        let mut options: BTreeMap<u32, Vec<&str>> = BTreeMap::new();
        for document in &self.items.code.documents {
            let Some(text) = self.items.code.texts.get(document.file) else {
                continue;
            };
            let arguments = Arguments::of(text);
            for name in document.names.iter().filter(|name| name.defines.is_none()) {
                let symbol = self.items.code.symbols.get(name.symbol);
                let builds = symbol.is_some_and(|symbol| {
                    CLAP.contains(&symbol.package)
                        && symbol.name() == "new"
                        && symbol.implements().is_some_and(|(of, _)| of == "Arg")
                });
                if !builds {
                    continue;
                }
                let Some(item) = self.items.around(document.file, name.line) else {
                    continue;
                };
                let told = arguments
                    .named(name.line, name.column, "new")
                    .into_iter()
                    .filter_map(|at| {
                        arguments.string(&arguments.after(at + "new".len())?)
                    });
                options.entry(item).or_default().extend(told);
            }
        }
        self.with_options(options)
    }

    /// The functions that build `options`.
    fn with_options(&self, options: BTreeMap<u32, Vec<&str>>) -> Vec<Door> {
        let doors = options.into_iter().filter_map(|(number, options)| {
            let item = self
                .items
                .items
                .get(number as usize)
                .filter(|item| !item.test)?;
            let program = program(&item.at.file, self.items.symbol(number)?.package);
            let words = Words::of(options.iter().copied());
            Some(Door {
                item: number,
                kind: Kind::Command,
                // A program may name each by a constant.
                name: match words.is_empty() {
                    true => format!("{program} with options"),
                    false => format!("{program} with {words}"),
                },
                tested: self.items.is_tested(number)
                    || options
                        .iter()
                        .any(|option| self.speaks(&format!("--{option}"))),
            })
        });
        doors.collect()
    }

    /// The public functions of the packages that no program of the repository uses: their callers are elsewhere.
    fn offered(&self) -> Vec<Door> {
        let used = self.items.used_packages();
        let offered = self.items.functions().filter_map(|(number, symbol)| {
            let package = self.items.symbol(number)?.package;
            let public = self.items.code.is_public(symbol);
            let item = self.items.items.get(number as usize)?;
            (public && !used.contains(package)).then(|| Door {
                item: number,
                kind: Kind::Public,
                name: item.name.clone(),
                tested: self.items.is_tested(number),
            })
        });
        offered.collect()
    }

    /// Whether a test speaks of `path`, up to its first part that is no fixed word.
    fn speaks(&self, path: &str) -> bool {
        let fixed = path.split(['{', ':', '<', '*']).next().unwrap_or_default();
        fixed.len() > 1 && self.spoken.contains(fixed)
    }
}

/// Whether another repository's code calls what implements its trait `name`, and nothing else says so.
pub(crate) fn is_called_there(name: &str) -> bool {
    !COMMON.contains(&name)
}
