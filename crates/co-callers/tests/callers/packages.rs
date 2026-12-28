//! Which packages ask a network or a database: a project's own rows, and those that nobody knows.

use crate::compiled::{
    Outcome,
    Program,
};
use co_callers::{
    IN_LOOP,
    NOT_KNOWN,
};
use std::collections::BTreeSet;

const MANIFEST: &str =
    "[package]\nname = \"NAME\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";

/// A package that leads to a socket, by the name of a real one.
const GULL: &str = "pub fn ask(_: u8) {}\n";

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

/// What the change of a program with `rules` as its `callers.toml` brings by the lint of loops that ask: the lint, the
/// line and the words of each find.
fn brings(rules: Option<&str>) -> Outcome<Vec<(String, u32, String)>> {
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
    program.write("src/lib.rs", LOOPS)?;
    let after = program.indexed()?;
    let finds = after.brings(&before, &BTreeSet::from(["src/lib.rs"]));
    let finds = finds.ok_or("our clippy made both")?.into_iter();
    let ours = finds.filter(|find| [IN_LOOP, NOT_KNOWN].contains(&find.lint.as_str()));
    Ok(ours.map(|find| (find.lint, find.line, find.says)).collect())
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
