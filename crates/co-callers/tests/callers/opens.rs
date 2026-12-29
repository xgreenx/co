//! The entry points of a program that is compiled: each kind, by what the compiler knows of the code.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_callers::Index;
use serde::Deserialize;

use crate::compiled::{
    Outcome,
    Program,
};

const PACKAGES: &str = "[workspace]\nmembers = [\"post\"]\nexclude = [\"axum\", \"clap\", \"jsonrpsee\", \"stand_in\", \
                        \"tokio\"]\nresolver = \"3\"\n";
const POST: &str = "[package]\nname = \"post\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\naxum = { path = \
                    \"../axum\" }\nclap = { path = \"../clap\" }\njsonrpsee = { path = \"../jsonrpsee\" }\nstand_in = { path \
                    = \"../stand_in\" }\ntokio = { path = \"../tokio\" }\n";
const AXUM: &str = "pub struct Router;

impl Router {
    pub fn route<M>(self, _: &str, _: M) -> Router {
        self
    }

    pub fn layer<L>(self, _: L) -> Router {
        self
    }
}

pub struct Methods;

impl Methods {
    pub fn layer<L>(self, _: L) -> Methods {
        self
    }
}

pub mod routing {
    use super::Methods;

    pub fn get<H>(_: H) -> Methods {
        Methods
    }

    pub fn post<H>(_: H) -> Methods {
        Methods
    }

    pub fn any<H>(_: H) -> Methods {
        Methods
    }
}

pub mod middleware {
    pub fn from_fn_with_state<S, H>(_: S, _: H) {}
}
";
const TOKIO: &str = "pub fn spawn<F: Future>(_: F) {}\n";
const CLAP: &str = "pub struct Arg;

impl Arg {
    pub fn new(_: &str) -> Arg {
        Arg
    }
}
";
const JSONRPSEE: &str = "pub struct RpcModule;

impl RpcModule {
    pub fn register_method<F>(&mut self, _: &str, _: F) {}
}
";
/// Macros that leave what they stand above and add something of their own, as those of the real crates do.
const STAND_IN: &str = "use proc_macro::TokenStream;

fn with(item: TokenStream, more: &str) -> TokenStream {
    let more: TokenStream = more.parse().unwrap();
    item.into_iter().chain(more).collect()
}

#[proc_macro_attribute]
pub fn get(_: TokenStream, item: TokenStream) -> TokenStream {
    with(item, \"const _: () = { struct Made; };\")
}

#[proc_macro_attribute]
pub fn path(_: TokenStream, item: TokenStream) -> TokenStream {
    with(item, \"const _: () = { struct Made; };\")
}

#[proc_macro_attribute]
pub fn wasm_bindgen(_: TokenStream, item: TokenStream) -> TokenStream {
    with(item, \"const _: () = { struct Made; };\")
}

#[proc_macro_attribute]
pub fn rpc(_: TokenStream, item: TokenStream) -> TokenStream {
    with(item, \"pub trait EthServer { fn balance(&self) -> u8; }\")
}
";
const MAIN: &str = r#"use axum::{Router, middleware::from_fn_with_state, routing::{any, get, post}};

const REST: &str = "/rest";

fn app() -> Router {
    Router::new_one()
        .route("/status", get(status))
        .route(
            "/say/{word}",
            post(Talk::say).layer(limit(")")),
        )
        .route("/raw", get(|| raw()))
        .route(REST, any(rest))
        .route(Shelf::<u8>::PLACE, get(placed))
        .layer(from_fn_with_state(1, admit))
}

trait Begins {
    fn new_one() -> Self;
}

impl Begins for Router {
    fn new_one() -> Router {
        Router
    }
}

struct Shelf<T>(T);

impl<T> Shelf<T> {
    const PLACE: &'static str = "/shelf";
}

fn placed() {}

fn status() {}

struct Talk;

impl Talk {
    fn say() {}
}

fn raw() {}

fn rest() {}

fn admit() {}

fn limit(_: &str) {}

fn methods(module: &mut jsonrpsee::RpcModule) {
    module.register_method("eth_call", called);
    module.register_method("eth_send", |_: u8| 1);
}

fn called() {}

async fn watch(_: u8) {}

fn first() -> u8 {
    1
}

const QUIET: &str = "quiet";

fn options() {
    clap::Arg::new("loud");
    clap::Arg::new(QUIET);
}

#[stand_in::rpc(server, namespace = "eth")]
pub trait Eth {
    fn balance(&self) -> u8;
}

struct Node;

impl EthServer for Node {
    fn balance(&self) -> u8 {
        1
    }
}

mod greeter_server {
    pub trait Greeter {
        fn hello(&self);
    }
}

impl greeter_server::Greeter for Node {
    fn hello(&self) {}
}

#[stand_in::get("/hello/{name}")]
async fn greets() {}

#[stand_in::path(
    get,
    path = "/words/{word}",
    responses((status = 200, description = "a word")),
)]
async fn defines() {}

/// Its comment.
#[unsafe(no_mangle)]
pub fn door() {}

extern "C" fn back() {}

unsafe extern "C" {
    fn elsewhere();
}

pub struct Held;

#[stand_in::wasm_bindgen]
impl Held {
    pub fn opens(&self) {}

    fn inner(&self) {}
}

fn main() {
    app();
    options();
    tokio::spawn(watch(first()));
    std::thread::spawn(|| methods(&mut jsonrpsee::RpcModule));
    std::thread::scope(|scope| {
        drop(std::thread::Builder::new().spawn_scoped(scope, sweeps));
    });
}

fn sweeps() {}

#[cfg(test)]
mod tests {
    #[test]
    fn it_answers() {
        let base = "http://here";
        drop(format!("{base}/say/hello"));
        drop(["post", "--loud"]);
    }

    fn helps() {
        axum::routing::get(helped);
    }

    fn helped() {}
}
"#;

/// An index as far as its entry points go.
#[derive(Deserialize)]
struct Entries {
    items: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    entry: Option<(String, String)>,
    tested: bool,
}

/// The entry points of an index.
pub(crate) trait Entered {
    /// What each one is and is called, by its function.
    fn entered(&self) -> Outcome<BTreeMap<String, String>>;
}

impl Entered for Index {
    fn entered(&self) -> Outcome<BTreeMap<String, String>> {
        let made: Entries = serde_json::from_slice(&self.written()?)?;
        let told = made.items.into_iter().filter_map(|item| {
            let (kind, name) = item.entry?;
            let tested = if item.tested { ", tested" } else { "" };
            Some((item.name, format!("{kind} {name}{tested}")))
        });
        Ok(told.collect())
    }
}

/// The manifest of the library `name`.
fn library(name: &str, more: &str) -> String {
    format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{more}"
    )
}

/// Breaks, each in turn: name a route by its function; take the function that a handler's layer calls for the handler; read
/// a path as the code writes it where a constant holds it, one of a generic type too; pass over a closure; leave out one of the kinds; take a function
/// of another language that the code names for one that it opens; or take one that a test hands to a server.
#[test]
fn what_starts_a_function_is_known_by_the_compiler() -> Outcome {
    let program = Program::of(&[
        ("Cargo.toml", PACKAGES),
        ("post/Cargo.toml", POST),
        ("post/src/main.rs", MAIN),
        ("axum/Cargo.toml", &library("axum", "")),
        ("axum/src/lib.rs", AXUM),
        ("tokio/Cargo.toml", &library("tokio", "")),
        ("tokio/src/lib.rs", TOKIO),
        ("clap/Cargo.toml", &library("clap", "")),
        ("clap/src/lib.rs", CLAP),
        ("jsonrpsee/Cargo.toml", &library("jsonrpsee", "")),
        ("jsonrpsee/src/lib.rs", JSONRPSEE),
        (
            "stand_in/Cargo.toml",
            &library("stand_in", "[lib]\nproc-macro = true\n"),
        ),
        ("stand_in/src/lib.rs", STAND_IN),
    ])?;
    let entries = program.indexed()?.entered()?;
    let known = [
        ("Held::opens", "export Held::opens"),
        ("Node::balance", "route EthServer::balance"),
        ("Node::hello", "route Greeter::hello"),
        ("Talk::say", "route POST /say/{word}, tested"),
        ("admit", "route admit"),
        ("app", "route GET /raw"),
        ("back", "export back"),
        ("called", "route eth_call"),
        ("defines", "route GET /words/{word}"),
        ("door", "export door"),
        ("greets", "route GET /hello/{name}"),
        ("main", "command post, tested"),
        ("methods", "route eth_send"),
        ("options", "command post with loud, quiet, tested"),
        ("placed", "route GET /shelf"),
        ("rest", "route /rest"),
        ("status", "route GET /status"),
        ("sweeps", "task sweeps"),
        ("watch", "task watch"),
    ];
    let known = known.map(|(name, entry)| (name.to_owned(), entry.to_owned()));
    assert_eq!(entries, BTreeMap::from(known));
    Ok(())
}

const BELL: &str = "pub struct Bell;

impl Bell {
    pub fn rings<F>(&self, _: &str, _: F) {}
}
";

/// Breaks: ask who calls a function that is handed to a package which no table names; pass over the project's row for it, or
/// over the first text as its name; or have a row for one function of a package take the place of the others.
#[test]
fn a_project_names_who_takes_its_functions() -> Outcome {
    let main = |more: &str, rest: &str| {
        format!(
            "use axum::routing::{{get, post}};\n\nfn main() {{\n    get(answers);\n    post(sends);\n{more}}}\n\n\
             fn answers() {{}}\n\nfn sends() {{}}\n{rest}"
        )
    };
    let uses = "[dependencies]\naxum = { path = \"axum\" }\nbell-kit = { path = \"bell\" }\n\n\
                [workspace]\nexclude = [\"axum\", \"bell\"]\n";
    let program = Program::of(&[
        ("Cargo.toml", &library("post", uses)),
        ("src/main.rs", &main("", "")),
        ("axum/Cargo.toml", &library("axum", "")),
        ("axum/src/lib.rs", AXUM),
        ("bell/Cargo.toml", &library("bell-kit", "")),
        ("bell/src/lib.rs", BELL),
    ])?;
    let before = program.indexed()?;
    let rings = "    bell_kit::Bell.rings(\"door\", opens);\n";
    program.write("src/main.rs", &main(rings, "\nfn opens() {}\n"))?;
    let after = program.indexed()?;
    let finds = after.brings(&before, &BTreeSet::from(["src/main.rs"]));
    let finds = finds.ok_or("our clippy made both")?.into_iter();
    let uncalled = finds.filter(|find| find.lint == "no-caller");
    assert_eq!(uncalled.map(|find| find.says).collect::<Vec<_>>(), [""; 0]);
    let told = |entries: BTreeMap<String, String>| {
        ["answers", "opens", "sends"].map(|name| entries.get(name).cloned())
    };
    let some = |entry: &str| Some(entry.to_owned());
    assert_eq!(
        told(after.entered()?),
        [some("route answers"), None, some("route sends")]
    );

    let rows = "[[entry]]\nkind = \"route\"\ntakes = [\"bell-kit::rings\"]\n\n\
                [[entry]]\nkind = \"task\"\ntakes = [\"axum::get\"]\n";
    program.write("callers.toml", rows)?;
    assert_eq!(
        told(program.indexed()?.entered()?),
        [
            some("task answers"),
            some("route door"),
            some("route sends")
        ]
    );
    Ok(())
}
