//! Which stored types are compared: one that went elsewhere, one that is read or written as another, and one whose form or
//! whose fields' types changed.

use super::{
    Changed as _,
    TYPES,
};
use crate::compiled::{
    Outcome,
    Program,
};
use co_callers::STORED;
use std::sync::LazyLock;

const OLD: &str = "
#![allow(dead_code)]
use serde::{Deserialize, Serialize};

pub mod old {
    #[derive(serde::Serialize, serde::Deserialize)]
    pub struct Grown { pub dev: u8 }

    #[derive(serde::Serialize, serde::Deserialize)]
    pub struct Same { pub dev: u8 }

    #[derive(serde::Serialize, serde::Deserialize)]
    pub struct Split { pub dev: u8 }

    #[derive(serde::Serialize, serde::Deserialize)]
    pub struct Whole { pub dev: u8 }

    #[derive(serde::Serialize, serde::Deserialize)]
    pub struct Unlike { pub dev: u8 }
}

#[derive(Serialize, Deserialize)]
pub struct Read { pub dev: u8 }

#[derive(Serialize, Deserialize)]
pub struct Kept { pub dev: u8 }

#[derive(Serialize, Deserialize)]
pub struct Worded { pub dev: u8 }

#[derive(Serialize, Deserialize)]
#[serde(from = \"WrittenAs\", into = \"WrittenAs\")]
pub struct Written { pub held: u8 }

#[derive(Serialize, Deserialize)]
pub struct WrittenAs { pub dev: u8 }

impl From<WrittenAs> for Written {
    fn from(of: WrittenAs) -> Written { Written { held: of.dev } }
}

impl From<Written> for WrittenAs {
    fn from(of: Written) -> WrittenAs { WrittenAs { dev: of.held } }
}

#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub struct Clear { pub dev: u8 }

#[derive(Serialize, Deserialize)]
pub struct Kinded { pub dev: u8 }

#[derive(Serialize, Deserialize)]
pub struct Loosened { pub dev: u8 }

#[derive(Serialize, Deserialize)]
pub struct Tightened { pub dev: u8 }

#[derive(Serialize, Deserialize)]
pub struct Id(pub u8);

#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub struct Around<'a, N>(N, #[serde(skip)] std::marker::PhantomData<&'a ()>);

#[derive(Serialize, Deserialize)]
pub struct Turned {
    pub fewer: u64,
    pub signed: i8,
    pub worded: String,
    pub empty: Option<u8>,
    pub within: Vec<u64>,
    pub wrapped: u8,
    #[serde(with = \"by_hand::seconds\")]
    pub taken: u32,
}

#[derive(Serialize, Deserialize)]
pub struct Widened {
    pub more: u8,
    pub signed: u8,
    pub parts: u64,
    pub list: Vec<u8>,
    pub maybe: u8,
    #[serde(skip_serializing_if = \"Option::is_none\")]
    pub empty: Option<u8>,
    pub named: u8,
    pub held: Box<Id>,
    pub moved: old::Same,
    pub grown: old::Grown,
    pub alike: Kept,
    pub wrapped: Kept,
    pub bare: Around<'static, Kept>,
    pub paired: (Kept, u8),
    pub ignored: String,
    #[serde(with = \"by_hand::seconds\")]
    pub taken: u32,
}
";

const NEW: &str = "
#![allow(dead_code)]
use serde::{Deserialize, Serialize};

pub mod new {
    #[derive(serde::Serialize, serde::Deserialize)]
    pub struct Grown { pub dev: u8, pub disk: u8 }

    #[derive(serde::Serialize, serde::Deserialize)]
    pub struct Same { pub dev: u8 }

    #[derive(serde::Serialize, serde::Deserialize)]
    pub struct Split { pub dev: u8, pub left: u8 }

    #[derive(serde::Serialize, serde::Deserialize)]
    pub struct Whole { pub dev: u8, pub left: u8 }

    #[derive(serde::Serialize, serde::Deserialize)]
    pub struct Unlike { pub other: u8 }
}

pub mod newer {
    #[derive(serde::Serialize, serde::Deserialize)]
    pub struct Split { pub dev: u8, pub right: u8 }

    #[derive(serde::Serialize, serde::Deserialize)]
    pub struct Whole { pub dev: u8 }
}

#[derive(Serialize, Deserialize)]
#[serde(from = \"ReadAs\")]
pub struct Read { pub dev: u8 }

#[derive(Deserialize)]
pub struct ReadAs { pub dev: u8, pub disk: u8 }

impl From<ReadAs> for Read {
    fn from(of: ReadAs) -> Read { Read { dev: of.dev } }
}

#[derive(Serialize, Deserialize)]
#[serde(from = \"KeptAs\")]
pub struct Kept { pub dev: u8, pub more: u8 }

#[derive(Deserialize)]
pub struct KeptAs { pub dev: u8 }

impl From<KeptAs> for Kept {
    fn from(of: KeptAs) -> Kept { Kept { dev: of.dev, more: 0 } }
}

#[derive(Serialize, Deserialize)]
#[serde(try_from = \"String\", into = \"String\")]
pub struct Worded { pub dev: u8 }

impl TryFrom<String> for Worded {
    type Error = String;
    fn try_from(of: String) -> Result<Worded, String> { Err(of) }
}

impl From<Worded> for String {
    fn from(_: Worded) -> String { String::new() }
}

#[derive(Serialize, Deserialize)]
pub struct Written { pub held: u8 }

#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub struct Clear { pub named: u8 }

#[derive(Serialize, Deserialize)]
pub enum Kinded { One, Two { dev: u8 } }

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub enum Loosened { New { disk: u8 }, Old { dev: u8 } }

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub enum Tightened { New { disk: u8 }, Newer { dev: u8, disk: u8 } }

#[derive(Serialize, Deserialize)]
pub struct Id(pub u8);

#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub struct Around<'a, N>(N, #[serde(skip)] std::marker::PhantomData<&'a ()>);

#[derive(Serialize, Deserialize)]
pub struct Turned {
    pub fewer: u32,
    pub signed: u8,
    pub worded: u8,
    #[serde(default)]
    pub empty: u8,
    pub within: Vec<u8>,
    pub wrapped: Around<'static, String>,
    #[serde(with = \"by_hand::minutes\")]
    pub taken: u32,
}

#[derive(Serialize, Deserialize)]
pub struct Widened {
    pub more: u64,
    pub signed: i16,
    pub parts: f64,
    pub list: std::collections::BTreeSet<u8>,
    pub maybe: Option<u8>,
    #[serde(default)]
    pub empty: u8,
    pub named: Id,
    pub held: u8,
    pub moved: new::Same,
    pub grown: new::Grown,
    pub alike: new::Same,
    pub wrapped: Around<'static, Kept>,
    pub bare: Kept,
    pub paired: Around<'static, (Kept, u16)>,
    pub ignored: serde::de::ignored_any::IgnoredAny,
    #[serde(with = \"by_hand::seconds\")]
    pub taken: String,
}
";

/// What the change of `OLD` to `NEW` is asked about: the key of each find and its words.
static ASKED: LazyLock<Vec<(String, String)>> =
    LazyLock::new(|| asked().expect("both compile"));

fn asked() -> Outcome<Vec<(String, String)>> {
    let program = Program::storing(&[(TYPES, OLD)])?;
    let before = program.indexed()?;
    program.write(TYPES, NEW)?;
    let finds = program.indexed()?.changed(&before)?;
    let ours = finds.into_iter().filter(|find| find.lint == STORED);
    Ok(ours.map(|find| (find.key, find.says)).collect())
}

/// What the finds about the type `of` name.
fn named(of: &str) -> Vec<&'static str> {
    let own = ASKED.iter().filter_map(|(key, _)| key.split_once("::"));
    own.filter(|(name, _)| *name == of)
        .map(|(_, named)| named)
        .collect()
}

/// Breaks: pass over a type that has another path now; ask about one that reads the same there; or take one that has nothing
/// in common with it for the one that went.
#[test]
fn a_type_that_went_elsewhere_is_compared_with_the_one_there() {
    assert_eq!(named("Grown"), ["disk"]);
    assert_eq!(named("Same"), Vec::<&str>::new());
    assert_eq!(named("Unlike"), Vec::<&str>::new());
}

/// Breaks: take the first of several, or say nothing of them; or ask where one of them reads it whole.
#[test]
fn several_that_may_have_taken_its_place_are_named() {
    assert_eq!(named("Split"), ["shop::new::Split,shop::newer::Split"]);
    assert_eq!(named("Whole"), Vec::<&str>::new());
    let says = ASKED.iter().map(|(_, says)| says.as_str());
    let says: Vec<&str> = says.filter(|says| says.starts_with("`Split`")).collect();
    assert!(
        says[0].contains("`tests/stored/shop.old.Split.json`"),
        "{says:?}"
    );
}

/// Breaks: compare a type by its own fields where it is read or written as another; or pass over it.
#[test]
fn a_type_is_compared_by_what_it_is_read_and_written_as() {
    assert_eq!(named("Read"), ["disk"]);
    assert_eq!(named("Kept"), Vec::<&str>::new());
    assert_eq!(named("Worded"), ["by its fields"]);
    assert_eq!(named("Written"), ["held,dev"]);
    assert_eq!(named("Clear"), Vec::<&str>::new());
}

/// Breaks: say nothing of a type that gets kinds; or ask where one of them reads what stood.
#[test]
fn a_struct_that_becomes_an_enum_is_asked_about() {
    assert_eq!(named("Kinded"), ["by its fields"]);
    assert_eq!(named("Tightened"), ["by its fields"]);
    assert_eq!(named("Loosened"), Vec::<&str>::new());
}

/// Breaks: say nothing of a field that holds another type; or ask about one whose new type reads the older one, a wrapper that is
/// stored as what it holds among them; or go by the type of one that a function of its own writes.
#[test]
fn a_field_that_gets_another_type_is_asked_about() {
    assert_eq!(
        named("Turned"),
        ["fewer,signed,worded,empty,within,wrapped,taken"]
    );
    assert_eq!(named("Widened"), Vec::<&str>::new());
}
