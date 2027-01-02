//! Checks as they are written and run, over the facts that our clippy writes of `cases.rs`, compiled as a library called
//! `cases`, and once as a program, and of `small.rs`.

mod awaits;
mod by_traits;
mod change;
mod compared;
mod groups;
mod language;
mod lends;
mod library;
mod made;
mod order;
mod origin;
mod outside;
mod places;
mod program;
mod typed;
mod untold;
mod words;

use std::{
    fs,
    path::Path,
    process::Command,
    sync::LazyLock,
};

use co_facts::flow::ASKED;
use co_intents::{
    Answer,
    Bound,
    Check,
    CrateFacts,
    Program,
    Refused,
    Truth,
};
use tempfile::TempDir;

/// The facts of `cases.rs` as a library.
static CASES: LazyLock<Vec<u8>> = LazyLock::new(|| written("cases", "lib"));

/// Those of `small.rs`.
static SMALL: LazyLock<Vec<u8>> = LazyLock::new(|| written("small", "lib"));

/// The facts that our clippy writes of a file beside this one as a crate of its name and of this type.
fn written(name: &str, crate_type: &str) -> Vec<u8> {
    let here = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/intents");
    written_in(Path::new(here), name, crate_type, &[])
}

/// The same of a file in this folder, with more options for the compiler.
fn written_in(source: &Path, name: &str, crate_type: &str, more: &[&str]) -> Vec<u8> {
    written_with(
        source,
        name,
        &[&["--crate-type", crate_type], more].concat(),
    )
}

/// The same with these options alone.
fn written_with(source: &Path, name: &str, with: &[&str]) -> Vec<u8> {
    let folder = TempDir::new().expect("a folder");
    let done = clippy()
        .args(["--crate-name", name])
        .args(with)
        .arg("--out-dir")
        .arg(folder.path())
        .arg(format!("{name}.rs"))
        .current_dir(source)
        .env_remove("CARGO_MANIFEST_DIR")
        .output()
        .expect("our clippy, which `clippy/build.sh` builds");
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    fs::read(folder.path().join(format!("{name}.flow"))).expect("the facts")
}

/// Our clippy, asked for the code of functions, in the compiler's place.
fn clippy() -> Command {
    let made = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../clippy/1.101.0/target/release/co-clippy"
    );
    let clippy = option_env!("TESTED_CLIPPY").unwrap_or(made);
    let sysroot = Command::new("rustc")
        .args(["--print", "sysroot"])
        .env("RUSTUP_TOOLCHAIN", "1.101.0")
        .output()
        .expect("the compiler");
    let sysroot = String::from_utf8(sysroot.stdout).expect("a path");
    let sysroot = Path::new(sysroot.trim_end());
    let mut command = Command::new(clippy);
    command
        .args(["rustc", "--edition", "2024", "--emit", "metadata"])
        .env(ASKED, "1")
        .env("SYSROOT", sysroot)
        .env("DYLD_LIBRARY_PATH", sysroot.join("lib"))
        .env("LD_LIBRARY_PATH", sysroot.join("lib"));
    command
}

/// A folder that holds the facts of `cases.rs`.
fn facts() -> TempDir {
    let folder = TempDir::new().expect("a folder");
    lay(folder.path(), "cases.flow");
    folder
}

/// Writes the facts of `cases.rs` into a file of `folder`.
fn lay(folder: &Path, file: &str) {
    fs::write(folder.join(file), &*CASES).expect("the facts");
}

/// What the one check of `text` finds.
fn run(text: &str) -> Result<Answer, Refused> {
    run_within(text, Bound::default())
}

/// The same with another end of the check.
fn run_within(text: &str, bound: Bound) -> Result<Answer, Refused> {
    let folder = facts();
    let facts = CrateFacts::read(folder.path()).expect("facts");
    let program = Program::new(&facts);
    let checks = Check::read(text).expect("a check");
    let [check] = checks.as_slice() else {
        panic!("{} checks", checks.len());
    };
    check.run_within(&program, bound)
}

/// What a check says of a place: yes, no, one of them unless a call that names no function does the step, or not known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Says {
    Holds,
    Not,
    HoldsUnless,
    NotUnless,
    Open,
}

/// What the check of these lines says of each function, in the order of the code.
fn says(lines: &str) -> Vec<(String, Says)> {
    says_of(run(&format!("check it\n{lines}")).expect("an answer"))
}

/// What an answer says of each of its places.
fn says_of(answer: Answer) -> Vec<(String, Says)> {
    let places = answer.places.into_iter().map(|place| {
        let says = match place.truth {
            Truth::Holds => Says::Holds,
            Truth::DoesNotHold(_) => Says::Not,
            Truth::HoldsUnless(_) => Says::HoldsUnless,
            Truth::DoesNotHoldUnless(_) => Says::NotUnless,
            Truth::NotKnown(_) => Says::Open,
        };
        let name = place.function.rsplit("::").next().unwrap_or_default();
        (name.to_owned(), says)
    });
    places.collect()
}

/// Why the check of these lines does not hold, or is not known, in the one place that it is about.
fn why(lines: &str) -> String {
    let answer = run(&format!("check it\n{lines}")).expect("an answer");
    match answer.places.as_slice() {
        [place] => match &place.truth {
            Truth::Holds => String::new(),
            Truth::DoesNotHold(why)
            | Truth::HoldsUnless(why)
            | Truth::DoesNotHoldUnless(why)
            | Truth::NotKnown(why) => why.clone(),
        },
        places => panic!("{} places", places.len()),
    }
}

/// The same with names that a test writes.
fn told<const N: usize>(places: [(&str, Says); N]) -> Vec<(String, Says)> {
    places.map(|(name, says)| (name.to_owned(), says)).into()
}
