//! Checks as they are written and run, over the compiler's facts of `cases.rs`.
//!
//! `cases.hex` is what the program that writes the facts says of `cases.rs`, compiled as a library called `cases` in
//! edition 2024, and `program.hex` the same of it as a program; `small.hex` is that of `small.rs`. Whoever changes one of them has
//! its facts written anew, as `driver/README.md` says.

mod language;
mod library;
mod made;
mod order;
mod origin;
mod places;
mod program;
mod untold;
mod words;

use std::{
    fs,
    path::Path,
};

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

/// A folder that holds the facts of `cases.rs`.
fn facts() -> TempDir {
    let folder = TempDir::new().expect("a folder");
    lay(folder.path(), "cases.facts");
    folder
}

/// Writes the facts of `cases.rs` into a file of `folder`.
fn lay(folder: &Path, file: &str) {
    lay_all(folder, file, include_str!("cases.hex"));
}

/// Writes these facts there.
fn lay_all(folder: &Path, file: &str, digits: &str) {
    let digits = digits.lines().flat_map(str::bytes);
    let digits: Vec<u8> = digits
        .map(|digit| char::from(digit).to_digit(16).expect("a digit") as u8)
        .collect();
    let bytes: Vec<u8> = digits.chunks(2).map(|two| two[0] * 16 + two[1]).collect();
    fs::write(folder.join(file), bytes).expect("the facts");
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
