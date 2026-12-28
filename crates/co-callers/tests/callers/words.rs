//! The words of a text that code goes by.

use std::{
    collections::BTreeSet,
    sync::LazyLock,
};

use crate::{
    compiled::{
        Outcome,
        Program,
    },
    lints::MANIFEST,
};

/// What gives a pattern its name; nothing of it runs.
const REGEX: &str = "pub struct Regex;

impl Regex {
    pub fn new(_: &str) -> Regex {
        Regex
    }

    pub fn is_match(&self, _: &str) -> bool {
        true
    }
}
";

/// A derive that writes a function which goes by a sentence.
const DERIVE: &str = r###"#[proc_macro_derive(Reads)]
pub fn reads(_: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let made = r##"impl Made {
        pub fn is_made(said: &str) -> bool {
            said.contains("was made here")
        }
    }"##;
    made.parse().expect("Rust")
}
"###;

/// Each function whose name begins with `goes` is found, and none of the others.
const READS: &str = r##"use std::{borrow::Cow, error, fmt, process::Output, str::FromStr, sync::LazyLock};

pub fn goes_by_a_method(said: &str) -> bool {
    said.contains("rate limit")
}

pub fn goes_by_an_equal(said: String) -> bool {
    said == "waits in the queue"
}

pub fn goes_by_an_arm(said: &str) -> u8 {
    match said {
        "is over" | "has ended" => 1,
        _ => 2,
    }
}

pub fn goes_by_a_let(said: &str) -> bool {
    if let "came late" = said { true } else { false }
}

const LIMIT: &str = "spending limit";

pub fn goes_by_a_constant(said: &str) -> bool {
    said.starts_with(LIMIT)
}

pub fn goes_by_a_joined(said: &str) -> bool {
    said.ends_with(concat!("the ", "end"))
}

pub fn goes_by_an_arm_of_a_constant(said: &str) -> bool {
    matches!(said, LIMIT)
}

const SIGNS: [&str; 2] = ["not our ref", "offline"];

pub fn goes_by_a_list(said: &str) -> bool {
    SIGNS.iter().any(|sign| said.contains(sign))
}

pub fn goes_by_a_loop(said: &str) -> bool {
    for sign in ["no such crate", "x"] {
        if said.contains(sign) {
            return true;
        }
    }
    false
}

static goes_by_a_pattern: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^(?P<who>\w+) by the agent [a-z ]+\.$"));

pub fn is_by_the_agent(said: &str) -> bool {
    goes_by_a_pattern.is_match(said)
}

pub fn goes_by_what_was_printed(ran: &Output) -> bool {
    String::from_utf8_lossy(&ran.stderr).trim().contains("offline")
}

pub fn goes_by_a_line_that_was_printed(ran: Output) -> bool {
    let said = String::from_utf8(ran.stdout).unwrap_or_default();
    said.lines().any(|line| line.starts_with("FAIL"))
}

#[derive(Debug)]
pub enum Fault {
    Failed { why: String },
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("it failed")
    }
}

impl error::Error for Fault {}

pub fn goes_by_an_error_s_field(fault: &Fault) -> bool {
    match fault {
        Fault::Failed { why } => why.contains("denied"),
    }
}

pub fn goes_by_an_error_s_text(fault: &Fault) -> bool {
    let said = fault.to_string();
    said.contains("denied")
}

pub fn goes_by_an_error_that_is_written(fault: Box<dyn error::Error>) -> bool {
    format!("it said {fault}").contains("denied")
}

pub fn compares_a_code(ran: &Output, fault: &Fault) -> bool {
    let Fault::Failed { why } = fault;
    let is_known = matches!(why.as_str(), "offline" | "denied") || why == "limited";
    is_known || String::from_utf8_lossy(&ran.stdout).trim() == "true"
}

pub struct Limits(bool);

impl TryFrom<&Output> for Limits {
    type Error = ();

    fn try_from(goes_by_a_parser_s_output: &Output) -> Result<Limits, ()> {
        let said = String::from_utf8_lossy(&goes_by_a_parser_s_output.stdout);
        Ok(Limits(said.contains("limited")))
    }
}

pub struct Reads;

impl FromStr for Reads {
    type Err = ();

    fn from_str(text: &str) -> Result<Reads, ()> {
        (text == "reads all").then_some(Reads).ok_or(())
    }
}

impl TryFrom<Cow<'_, str>> for Reads {
    type Error = ();

    fn try_from(text: Cow<'_, str>) -> Result<Reads, ()> {
        text.contains("reads all").then_some(Reads).ok_or(())
    }
}

pub struct Wording(&'static str);

impl Wording {
    pub fn is_in(&self, text: &str) -> bool {
        text.contains(self.0)
    }
}

const DENIED: Wording = Wording("was denied here");

pub fn asks_a_wording(ran: &Output) -> bool {
    DENIED.is_in(&String::from_utf8_lossy(&ran.stderr))
}

pub fn compares_an_id(said: &str) -> bool {
    said == "words-decide" || said.contains("src/lib.rs") || said.starts_with("--locked")
}

pub fn compares_one_word(said: &str) -> bool {
    said.contains("offline")
}

pub fn cuts_at_a_sign(ran: &Output) -> bool {
    String::from_utf8_lossy(&ran.stdout).split_once(": ").is_some()
}

pub fn compares_what_it_wrote(name: &str) -> bool {
    name.contains(&format!("{name} is there"))
}

pub fn compares_two_constants() -> bool {
    LIMIT == "spending limit"
}

pub fn looks_into_a_list(all: &[String], one: &str) -> bool {
    all.iter().any(|name| name == one)
}

pub fn compares_a_name(shown: &Shown) -> bool {
    shown.name.contains("offline")
}

pub struct Shown {
    pub name: String,
}

#[derive(derives::Reads)]
pub struct Made;

#[cfg(test)]
mod tests {
    #[test]
    fn compares_in_a_test() {
        assert!("a rate limit".to_owned().contains("rate limit"));
    }
}
"##;

/// Each find in [`READS`], as it says it.
static FOUND: LazyLock<Vec<String>> = LazyLock::new(|| found().expect("it compiles"));

fn found() -> Outcome<Vec<String>> {
    let program = Program::of(&[
        (
            "Cargo.toml",
            &format!(
                "{}[dependencies]\nregex = {{ path = \"regex\" }}\nderives = {{ path = \"derives\" }}\n[workspace]\nexclude = [\"regex\", \"derives\"]\n",
                MANIFEST.replace("NAME", "reads")
            ),
        ),
        ("regex/Cargo.toml", &MANIFEST.replace("NAME", "regex")),
        ("regex/src/lib.rs", REGEX),
        (
            "derives/Cargo.toml",
            &format!(
                "{}[lib]\nproc-macro = true\n",
                MANIFEST.replace("NAME", "derives")
            ),
        ),
        ("derives/src/lib.rs", DERIVE),
        ("src/lib.rs", "pub fn first() {}\n"),
    ])?;
    let before = program.indexed()?;
    program.write("src/lib.rs", READS)?;
    let after = program.indexed()?;
    let finds = after.brings(&before, &BTreeSet::from(["src/lib.rs"]));
    let finds = finds.ok_or("our clippy made both")?.into_iter();
    let finds = finds.filter(|find| find.lint == "words-decide");
    Ok(finds.map(|find| find.says).collect())
}

/// Whether `function` goes by `words`.
fn goes(function: &str, words: &str) -> bool {
    FOUND.contains(&format!("`{function}` goes by the words {words:?}"))
}

/// Breaks: take one word for a sentence; leave out a method, `==`, an arm, a `let`, a constant, a list or a pattern; or read
/// the signs of a pattern for its words.
#[test]
fn a_sentence_that_decides_is_found_in_any_text() {
    for (function, words) in [
        ("goes_by_a_method", "rate limit"),
        ("goes_by_an_equal", "waits in the queue"),
        ("goes_by_an_arm", "is over"),
        ("goes_by_an_arm", "has ended"),
        ("goes_by_a_let", "came late"),
        ("goes_by_a_constant", "spending limit"),
        ("goes_by_a_joined", "the end"),
        ("goes_by_an_arm_of_a_constant", "spending limit"),
        ("goes_by_a_list", "not our ref"),
        ("goes_by_a_loop", "no such crate"),
        ("goes_by_a_pattern", "by the agent"),
    ] {
        assert!(goes(function, words), "{function} in {:#?}", *FOUND);
    }
    assert!(!goes("goes_by_a_list", "offline"));
}

/// Breaks: leave out what a program printed, line by line too; an error's field, its text, or a text that it stands in; or
/// let a parser of such an output go.
#[test]
fn one_word_of_a_program_or_an_error_is_found() {
    for (function, word) in [
        ("goes_by_what_was_printed", "offline"),
        ("goes_by_a_line_that_was_printed", "FAIL"),
        ("goes_by_an_error_s_field", "denied"),
        ("goes_by_an_error_s_text", "denied"),
        ("goes_by_an_error_that_is_written", "denied"),
        ("try_from", "limited"),
    ] {
        assert!(goes(function, word), "{function} in {:#?}", *FOUND);
    }
}

/// Breaks: find what a type reads of a text, the words that a type of their own keeps, an id, a path or an option, one word of a
/// text that nobody knows or that is all of an answer, a sign, a text made at run time, two constants, a name in a list, what a
/// derive wrote, or a test.
#[test]
fn nothing_else_is_found() {
    let is_known = |says: &&String| {
        says.starts_with("`goes_")
            || says.starts_with("`try_from` goes by the words \"limited\"")
    };
    let others: Vec<&String> = FOUND.iter().filter(|says| !is_known(says)).collect();
    assert!(others.is_empty(), "{others:#?}");
}
