//! Which packages ask a network or a database: a project's own rows, and those that nobody knows.

use crate::compiled::{
    Outcome,
    Program,
};
use co_callers::{
    IN_LOOP,
    Index,
    NOT_KNOWN,
};
const MANIFEST: &str =
    "[package]\nname = \"NAME\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";

/// A package that leads to a socket, by the name of a real one.
const GULL: &str = "pub struct Egg(pub u8);

pub fn ask(_: u8) {}

pub fn write(_: u8) {}

pub trait Asks {
    fn asks(&self) {}
}

impl<T> Asks for T {}

#[macro_export]
macro_rules! lay {
    ($egg:expr) => {
        $egg
    };
}
";

/// The loops of the change. `tern` is called outside of one alone, and `crab` leads to no socket.
const LOOPS: &str = "
fn through(one: u8) {
    gull::ask(one);
}

pub fn straight(all: &[u8]) {
    for one in all {
        gull::ask(*one);
    }
}

pub fn by_another(all: &[u8]) {
    for one in all {
        through(*one);
    }
}

pub fn once(one: u8, all: &[u8]) {
    tern::ask(one);
    for one in all {
        crab::ask(*one);
    }
}

pub fn with_a_known_one(all: &[u8]) {
    for one in all {
        plover::ask(*one);
        let _ = std::process::Command::new(\"true\").status();
    }
}

pub fn over_the_net(all: &[std::net::SocketAddr]) {
    for one in all {
        let _ = std::net::TcpStream::connect(one);
    }
}

pub fn by_a_socket_itself(all: &[u8]) {
    for one in all {
        socket2::connect(*one);
    }
}
";

/// The loops of a program that writes by `gull::write` what it may look at by `gull::ask`, and of which nobody knows whether
/// `tern` asks.
const TURNS: &str = "use std::{future::Future, thread::sleep, time::Duration};

fn look(one: u8) {
    gull::ask(one);
}

fn write_some(one: u8) {
    if one > 1 {
        gull::write(one);
    }
}

fn settle(one: u8) {
    gull::write(one);
    gull::ask(one);
}

pub fn writes(all: &[u8]) {
    for one in all {
        write_some(*one);
    }
}

pub fn looks_and_writes(all: &[u8]) {
    for one in all {
        look(*one);
        settle(*one);
    }
}

pub fn looks_at_what_it_made(all: &[u8]) {
    all.iter().for_each(|one| {
        let made = *one + 1;
        gull::ask(made);
        gull::write(made);
    });
}

pub fn settles(all: &[u8]) {
    for one in all {
        settle(*one);
    }
}

pub fn looks_below(all: &[u8]) {
    for one in all {
        settle(*one);
        look(*one);
    }
}

pub fn looks_at_another(all: &[u8], other: u8) {
    for one in all {
        look(other);
        write_some(*one);
    }
}

pub fn settles_as_well(all: &[u8]) {
    for one in all {
        look(*one);
        write_some(*one);
        settle(*one);
    }
}

fn is_fine(one: u8) -> Result<(), u8> {
    if one > 1 { Ok(()) } else { Err(one) }
}

pub fn tries_again(all: &[u8]) {
    for one in all {
        while let Err(low) = is_fine(*one) {
            gull::ask(low);
            sleep(Duration::from_secs(1));
        }
        loop {
            match is_fine(*one) {
                Ok(()) => break,
                Err(low) => {
                    gull::ask(low);
                    sleep(Duration::from_secs(1));
                }
            }
        }
    }
}

pub fn tells_of_an_error(all: &[u8]) {
    for one in all {
        if let Err(low) = is_fine(*one) {
            gull::ask(low);
        }
    }
}

async fn soon(one: u8) {
    gull::ask(one);
}

fn block_on(soon: impl Future<Output = ()>) {
    drop(soon);
}

pub fn blocks(all: &[u8]) {
    for one in all {
        block_on(soon(*one));
    }
}

pub fn by_its_name(all: &[u8]) {
    all.iter().copied().for_each(gull::ask);
}

pub struct Fault;

impl From<u8> for Fault {
    fn from(low: u8) -> Fault {
        tern::ask(low);
        Fault
    }
}

pub fn calls_nobody(all: &[u8]) -> Result<Vec<tern::Egg>, Fault> {
    let mut eggs = Vec::new();
    for one in all {
        is_fine(*one)?;
        eggs.push(tern::Egg(tern::lay!(*one)));
    }
    Ok(eggs)
}

pub fn by_a_trait_of_every_type(all: &[u8]) {
    for one in all {
        tern::Asks::asks(one);
    }
}

fn asks_for(one: u8) -> u8 {
    gull::ask(one);
    one
}

fn sends_by(one: u8, by: u8) -> u8 {
    gull::write(one);
    by
}

pub fn looks_inside_of_a_write(all: &[u8]) {
    for one in all {
        sends_by(
            *one,
            asks_for(*one),
        );
    }
}

pub fn writes_by_the_last(all: &[u8]) {
    let mut last = 0;
    for one in all {
        asks_for(*one);
        last = sends_by(*one, last);
    }
}

fn is_there(one: u8) -> Result<(), u8> {
    is_fine(asks_for(one))
}

pub fn tries_an_ask(all: &[u8]) {
    for one in all {
        if let Err(low) = is_there(*one) {
            gull::ask(low);
            sleep(Duration::from_secs(1));
        }
    }
}

pub fn tries_an_ask_again(all: &[u8]) {
    for one in all {
        while let Err(low) = is_there(*one) {
            gull::ask(low);
            sleep(Duration::from_secs(1));
        }
    }
}
";

/// What the change of a program with `rules` as its `callers.toml` to `LOOPS` brings by the lint of loops that ask: the
/// lint, the line and the words of each find.
fn brings(rules: Option<&str>) -> Outcome<Vec<Told>> {
    brought(LOOPS, rules)
}

/// A find: its lint, its line and its words.
type Told = (String, u32, String);

/// The same of a change to `loops`.
fn brought(loops: &str, rules: Option<&str>) -> Outcome<Vec<Told>> {
    let package = |name: &str, more: &str| MANIFEST.replace("NAME", name) + more;
    let bird = |name: &str, on: &str| {
        let on = format!("[dependencies]\n{on} = {{ path = \"../{on}\" }}\n");
        package(name, &on)
    };
    let program = Program::of(&[
        (
            "Cargo.toml",
            &package(
                "shore",
                "[dependencies]\ncrab = { path = \"crab\" }\ngull = { path = \"gull\" }\nplover = { path = \"plover\" }\n\
                 socket2 = { path = \"socket2\" }\ntern = { path = \"tern\" }\n[workspace]\nexclude = [\"crab\", \"gull\", \"plover\", \"socket2\", \"tern\"]\n",
            ),
        ),
        ("src/lib.rs", ""),
        ("crab/Cargo.toml", &package("crab", "")),
        ("crab/src/lib.rs", GULL),
        ("gull/Cargo.toml", &bird("gull", "tern")),
        ("gull/src/lib.rs", GULL),
        ("plover/Cargo.toml", &bird("plover", "socket2")),
        ("plover/src/lib.rs", GULL),
        ("tern/Cargo.toml", &bird("tern", "socket2")),
        ("tern/src/lib.rs", GULL),
        ("socket2/Cargo.toml", &package("socket2", "")),
        ("socket2/src/lib.rs", "pub fn connect(_: u8) {}\n"),
    ])?;
    if let Some(rules) = rules {
        program.write("callers.toml", rules)?;
    }
    let before = program.indexed()?;
    program.write("src/lib.rs", loops)?;
    program.told(&before, &["src/lib.rs"])
}

/// A program whose loops are told.
trait Tells {
    /// The finds of its loops that ask, in the `files` that changed since `before`.
    fn told(&self, before: &Index, files: &[&str]) -> Outcome<Vec<Told>>;
}

impl Tells for Program {
    fn told(&self, before: &Index, files: &[&str]) -> Outcome<Vec<Told>> {
        let files = files.iter().copied().collect();
        let finds = self.indexed()?.brings(before, &files);
        let finds = finds.ok_or("our clippy made both")?.into_iter();
        let ours =
            finds.filter(|find| [IN_LOOP, NOT_KNOWN].contains(&find.lint.as_str()));
        Ok(ours.map(|find| (find.lint, find.line, find.says)).collect())
    }
}

/// What is found whatever the project's rows say.
fn known() -> [(String, u32, String); 3] {
    [
        (
            IN_LOOP.to_owned(),
            28,
            "a loop in `with_a_known_one` calls `status` once for each item".to_owned(),
        ),
        (
            IN_LOOP.to_owned(),
            34,
            "a loop in `over_the_net` calls `connect` once for each item".to_owned(),
        ),
        (
            IN_LOOP.to_owned(),
            40,
            "a loop in `by_a_socket_itself` calls `connect` once for each item"
                .to_owned(),
        ),
    ]
}

/// Breaks: pass over one that leads to a socket through another, or one that opens it; or name a package twice, one that no loop calls, one that
/// leads to no socket, or one beside a call that is known to ask.
#[test]
fn a_package_that_nobody_knows_is_named_where_a_loop_calls_it() -> Outcome {
    let unknown = (NOT_KNOWN.to_owned(), 8, "`ask` of `gull`".to_owned());
    let [first, second, third] = known();
    assert_eq!(brings(None)?, [unknown, first, second, third]);
    Ok(())
}

/// The file has rows of packages alone. Breaks: demand an `[[entry]]` beside them; go by our rows before the project's; or by
/// the shorter of two names that fit.
#[test]
fn a_project_says_which_of_its_packages_ask() -> Outcome {
    let asks = brings(Some(
        "[[package]]\nname = \"gull\"\ncalls = [\"ask\"]\n[[package]]\nname = \"gul*\"\n[[package]]\nname = \"plov*\"\n[[package]]\nname = \"std\"\n",
    ))?;
    let says = |line, says: &str| (IN_LOOP.to_owned(), line, says.to_owned());
    assert_eq!(
        asks,
        [
            says(8, "a loop in `straight` calls `ask` once for each item"),
            says(
                14,
                "a loop in `by_another` calls `through` once for each item, which asks through `gull::ask`"
            ),
            says(
                40,
                "a loop in `by_a_socket_itself` calls `connect` once for each item"
            ),
        ]
    );

    let nobody = brings(Some("[[package]]\nname = \"gull\"\n"))?;
    assert_eq!(nobody, known());
    Ok(())
}

/// Breaks: name a loop of writes, or a read of an item that the same turn writes; or leave out a function that reads and
/// writes where no read stands above it, a read of what no turn changes, or a second write. Then: name a pause between two
/// tries, a struct, a macro or what `?` does with an error; or leave out what `block_on` waits for, a function by its name, or
/// one of a package's trait that every type has. Or: name a read in the write's own arguments on a line of its own, or one
/// before a write that takes what the last turn's gave; or pass over an ask that is tried again on the line where the pause begins.
#[test]
fn a_loop_that_has_to_ask_in_turn_is_no_find() -> Outcome {
    let rules = "[[package]]\nname = \"gull\"\ncalls = [\"ask\"]\nsends = [\"write\"]\n";
    let through = |line, by: &str, calls: &str| {
        let says = format!(
            "a loop in `{by}` calls `{calls}` once for each item, which asks through `gull::ask`"
        );
        (IN_LOOP.to_owned(), line, says)
    };
    let itself = |line, by: &str| {
        let says = format!("a loop in `{by}` calls `ask` once for each item");
        (IN_LOOP.to_owned(), line, says)
    };
    let tried = |line, by: &str| {
        let says = format!(
            "a loop in `{by}` calls `is_there` once for each item, which asks through `asks_for` > `gull::ask`"
        );
        (IN_LOOP.to_owned(), line, says)
    };
    assert_eq!(
        brought(TURNS, Some(rules))?,
        [
            through(41, "settles", "settle"),
            through(47, "looks_below", "settle"),
            through(54, "looks_at_another", "look"),
            through(63, "settles_as_well", "settle"),
            itself(92, "tells_of_an_error"),
            through(107, "blocks", "soon"),
            itself(112, "by_its_name"),
            (NOT_KNOWN.to_owned(), 135, "`asks` of `tern`".to_owned()),
            tried(172, "tries_an_ask"),
            tried(181, "tries_an_ask_again"),
        ]
    );
    Ok(())
}

/// Breaks: walk through the code of an error once more for each error around it, which doubles the work with each.
#[test]
fn errors_inside_of_errors_are_read_once() -> Outcome {
    const DEEP: usize = 40;
    let on_errors = "if let Err(low) = is_fine(*one) {\n".repeat(DEEP);
    let ends = "}\n".repeat(DEEP);
    let loops = [
        "fn is_fine(one: u8) -> Result<(), u8> { Err(one) }\n",
        "pub fn deep(all: &[u8]) {\nfor one in all {\n",
        &on_errors,
        "gull::ask(low);\nstd::thread::sleep(std::time::Duration::ZERO);\n",
        &ends,
        "gull::ask(*one);\n}\n}\n",
    ]
    .concat();
    let rules = "[[package]]\nname = \"gull\"\ncalls = [\"ask\"]\n";
    let line = u32::try_from(2 * DEEP)? + 6;
    let says = "a loop in `deep` calls `ask` once for each item".to_owned();
    assert_eq!(
        brought(&loops, Some(rules))?,
        [(IN_LOOP.to_owned(), line, says)]
    );
    Ok(())
}

/// `gull` leads to a socket by a feature that the first workspace alone switches on. Breaks: judge a crate by the lock of
/// another workspace, or by one in its own folder.
#[test]
fn a_crate_is_judged_by_the_lock_of_its_own_workspace() -> Outcome {
    const LOOP: &str = "pub fn asks(all: &[u8]) {\n    for one in all {\n        gull::ask(*one);\n    }\n}\n";
    let package = |name: &str, more: &str| MANIFEST.replace("NAME", name) + more;
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[workspace]\nresolver = \"3\"\nmembers = [\"cove\"]\nexclude = [\"gull\", \"inland\", \"socket2\"]\n",
        ),
        (
            "cove/Cargo.toml",
            &package(
                "cove",
                "[dependencies]\ngull = { path = \"../gull\", features = [\"far\"] }\n",
            ),
        ),
        ("cove/src/lib.rs", ""),
        (
            "inland/Cargo.toml",
            &package(
                "inland",
                "[dependencies]\ngull = { path = \"../gull\" }\n[workspace]\n",
            ),
        ),
        ("inland/src/lib.rs", ""),
        (
            "gull/Cargo.toml",
            &package(
                "gull",
                "[features]\nfar = [\"dep:socket2\"]\n[dependencies]\nsocket2 = { path = \"../socket2\", optional = true }\n",
            ),
        ),
        ("gull/src/lib.rs", GULL),
        ("socket2/Cargo.toml", &package("socket2", "")),
        ("socket2/src/lib.rs", "pub fn connect(_: u8) {}\n"),
    ])?;
    let before = program.indexed()?;
    let files = ["cove/src/lib.rs", "inland/src/lib.rs"];
    for file in files {
        program.write(file, LOOP)?;
    }
    let unknown = (NOT_KNOWN.to_owned(), 3, "`ask` of `gull`".to_owned());
    assert_eq!(program.told(&before, &files)?, [unknown]);
    Ok(())
}
