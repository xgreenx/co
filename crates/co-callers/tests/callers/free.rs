//! Which free functions belong on a type: what holds a value alone is told by its form, and by a project's own rows.

use crate::compiled::{
    Outcome,
    Program,
};
use co_fixtures::github::Repo as _;
use std::collections::BTreeSet;

const MANIFEST: &str =
    "[package]\nname = \"NAME\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";

/// A package of somebody else's.
const MINT: &str = "
#[derive(PartialEq)]
pub struct Coin(pub u64);
pub struct Pile(Vec<Coin>);
impl FromIterator<Coin> for Pile {
    fn from_iter<T: IntoIterator<Item = Coin>>(all: T) -> Pile {
        Pile(all.into_iter().collect())
    }
}
#[derive(PartialEq)]
pub enum Metal {
    Tin,
}
pub struct Press;
#[derive(PartialEq)]
pub struct Order {
    pub coins: u64,
}
#[derive(PartialEq)]
pub struct Key(u64);
pub struct Stamp;
";

/// A package of the same workspace.
const TILL: &str = "#[derive(PartialEq)]\npub struct Coin;\npub struct Drawer;\n";

/// The change. A type of the standard library stands beside each of the others' that is like it.
const TAKES: &str = "
use mint::{Coin, Key, Metal, Order, Pile, Press, Stamp};
use std::collections::BinaryHeap;

pub fn coin(_one: &Coin) {}
pub fn pile(_one: &Pile) {}
pub fn metal(_one: &Metal) {}
pub fn text(_one: &String) {}
pub fn heap(_one: &BinaryHeap<u8>) {}
pub fn range(_one: &std::ops::Range<u8>) {}

pub fn press(_one: &Press) {}
pub fn order(_one: &Order) {}
pub fn ours(_one: &till::Coin) {}
pub fn child(_one: &std::process::Child) {}

pub fn key(_one: &Key) {}
pub fn stamp(_one: &Stamp) {}

pub fn melts(_one: Press) -> Coin {
    Coin(1)
}
pub fn opens(_one: Press) -> till::Drawer {
    till::Drawer
}
pub fn turns(_one: Press) -> impl Iterator<Item = u8> {
    std::iter::empty()
}
pub fn lays(_one: Press) -> [till::Coin; 1] {
    [till::Coin]
}
pub fn pays(_one: Press) -> Vec<(u8, till::Coin)> {
    Vec::new()
}
";

/// The functions that the lint names where the program has `rules` as its `callers.toml`, each with its type.
fn named(rules: Option<&str>) -> Outcome<Vec<String>> {
    let package = |name: &str, more: &str| MANIFEST.replace("NAME", name) + more;
    let program = Program::of(&[
        (
            "Cargo.toml",
            &package(
                "shop",
                "[dependencies]\nmint = { path = \"mint\" }\ntill = { path = \"till\" }\n[workspace]\nmembers = [\"till\"]\nexclude = [\"mint\"]\n",
            ),
        ),
        ("src/lib.rs", ""),
        ("mint/Cargo.toml", &package("mint", "")),
        ("mint/src/lib.rs", MINT),
        ("till/Cargo.toml", &package("till", "")),
        ("till/src/lib.rs", TILL),
    ])?;
    if let Some(rules) = rules {
        program.write("callers.toml", rules)?;
    }
    let before = program.indexed()?;
    program.write("src/lib.rs", TAKES)?;
    let after = program.indexed()?;
    let finds = after.brings(&before, &BTreeSet::from(["src/lib.rs"]));
    let finds = finds.ok_or("our clippy made both")?.into_iter();
    let ours = finds.filter(|find| find.lint == "free-function");
    let named = ours.map(|find| {
        let says = find.says.split(':').next().unwrap_or_default();
        says.replace("fn ", "").replace("belongs on ", "")
    });
    Ok(named.collect())
}

/// Breaks: name a function on another's type that compares, that others make up or that is one of some kinds; pass over
/// one on a record, on a type of the same workspace or on an object; or take what makes one from another for a method.
#[test]
fn a_value_is_told_by_the_form_of_its_type() -> Outcome {
    assert_eq!(
        named(None)?,
        [
            "press Press",
            "order Order",
            "ours Coin",
            "child Child",
            "stamp Stamp",
            "melts Press",
        ]
    );
    Ok(())
}

/// Breaks: go by the form before the project's rows, by the name of a type without its crate, or by a row in one
/// direction alone.
#[test]
fn a_project_says_what_the_form_of_a_type_does_not_tell() -> Outcome {
    let rules = "
[[type]]
name = \"mint::Key\"
value = false
why = \"It signs.\"
[[type]]
name = \"mint::Stamp\"
value = true
why = \"Its package leaves out the comparison.\"
[[type]]
name = \"till::Drawer\"
value = true
why = \"It is a number.\"
[[type]]
name = \"gone::Press\"
value = true
why = \"Another package's.\"
";
    assert_eq!(
        named(Some(rules))?,
        [
            "press Press",
            "order Order",
            "ours Coin",
            "child Child",
            "key Key",
            "melts Press",
            "opens Press",
        ]
    );
    Ok(())
}

/// Breaks: take a row whose name fits no type, or one that gives no reason.
#[test]
fn a_row_of_a_type_has_its_crate_and_its_reason() -> Outcome {
    for (row, wants) in [
        (
            "name = \"Key\"\nvalue = false\nwhy = \"It signs.\"",
            "`Key` is no type: write `<crate>::<name>`",
        ),
        (
            "name = \"mint::keys::Key\"\nvalue = false\nwhy = \"It signs.\"",
            "`mint::keys::Key` is no type",
        ),
        (
            "name = \"mint::Key\"\nvalue = false\nwhy = \" \"",
            "`why` is empty",
        ),
        ("name = \"mint::Key\"\nvalue = false", "missing field `why`"),
    ] {
        let program = Program::of(&[
            ("Cargo.toml", &MANIFEST.replace("NAME", "shop")),
            ("src/lib.rs", ""),
            ("callers.toml", &format!("[[type]]\n{row}\n")),
        ])?;
        let commit = program.path().commit_all("the program");
        let made = program.compile(&commit)?;
        let refused = String::from_utf8(made.stderr)?;
        assert!(
            !made.status.success() && refused.contains(wants),
            "{refused}"
        );
    }
    Ok(())
}
