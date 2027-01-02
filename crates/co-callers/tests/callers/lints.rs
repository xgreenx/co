//! What a change brings by the lints. A program is compiled before the change and after it, in one folder, and each test
//! reads the two indexes.

use crate::{
    compiled::{
        Outcome,
        Program,
    },
    scriptlints::Place,
};
use co_callers::{
    Asked,
    Brought,
    Index,
    NoIndex,
    Readers,
    Shelf,
    Touched,
    Unseen,
    Uses,
    Why,
};
use co_core::{
    Globs,
    Sha,
    ShortSha as _,
    System,
};
use co_fixtures::{
    github::Repo as _,
    logs::Warnings,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::LazyLock,
};
use tracing::Level;

/// A crate of another repository, by the traits and the derives of the real one.
pub(crate) const SERDE: &str = "pub use serde_derive::{Deserialize, Serialize};

pub trait Serialize {}
pub trait Deserialize {}
";

pub(crate) const SERDE_DERIVE: &str = "use proc_macro::{TokenStream, TokenTree};

fn derived(of: &str, item: TokenStream) -> TokenStream {
    let mut words = item.into_iter();
    let is_kind = |word: &TokenTree| {
        matches!(word, TokenTree::Ident(word) if [\"struct\", \"enum\"].contains(&word.to_string().as_str()))
    };
    words.find(is_kind);
    let name = words.next().unwrap();
    // Its parameters, none of which has a bound.
    let is = |word: &TokenTree, mark| matches!(word, TokenTree::Punct(word) if word.as_char() == mark);
    let given: TokenStream = match words.next() {
        Some(word) if is(&word, '<') => words.take_while(|word| !is(word, '>')).collect(),
        _ => TokenStream::new(),
    };
    let code = format!(\"#[automatically_derived] impl<{given}> ::serde::{of} for {name}<{given}> {{}}\");
    code.parse().unwrap()
}

#[proc_macro_derive(Serialize, attributes(serde))]
pub fn serialize(item: TokenStream) -> TokenStream {
    derived(\"Serialize\", item)
}

#[proc_macro_derive(Deserialize, attributes(serde))]
pub fn deserialize(item: TokenStream) -> TokenStream {
    derived(\"Deserialize\", item)
}
";

/// Another one, by the places of the real one's sockets.
const TOKIO: &str = "pub mod net {
    pub mod tcp {
        pub struct TcpStream;
        impl TcpStream {
            pub fn connect(_: &str) {}
        }
    }
    pub mod unix {
        pub struct UnixStream;
        impl UnixStream {
            pub fn connect(_: &str) {}
        }
    }
}
";

/// The library beside the program: `heat` starts a program, and `cool` none.
const OVEN: &str = "use std::process::Command;

pub struct Oven;
pub struct Bun;

pub trait Heats {
    fn heat(&self, bun: &Bun) -> bool;
}

impl Heats for Oven {
    fn heat(&self, _: &Bun) -> bool {
        coal::burns();
        Command::new(\"gas\").status().is_ok()
    }
}

pub fn idle() {}

fn size() -> u8 {
    4
}
";

/// What the library loses: `cool` calls `size` before the change alone.
const COOLED: &str = "
pub fn cool(_: u8) -> bool {
    size() > 3
}
";

/// What it gets.
const COOLS: &str = "
pub fn cool(_: u8) -> bool {
    true
}

pub fn lonely() -> u8 {
    below()
}

fn below() -> u8 {
    struct Local;
    #[automatically_derived]
    impl Default for Local {
        fn default() -> Self {
            given();
            Local
        }
    }
    let _ = Local::default();
    8
}

fn given() {}

#[must_use]
#[inline]
pub fn again(times: u8) -> u8 {
    if times > 0 { again(times - 1) } else { 0 }
}

pub fn tested() {}

#[test]
fn a_test() {
    tested();
}

#[unsafe(no_mangle)]
pub fn handed() {}

#[cfg(feature = \"test-helpers\")]
pub mod helpers {
    pub fn helps() {}
}

pub trait Reads {
    fn read(&self) -> u8 {
        1
    }
}

impl Reads for Oven {
    fn read(&self) -> u8 {
        2
    }
}
";

/// What stands before the change and after it.
const STOOD: &str = "use oven::{Bun, Heats, Oven, cool};

pub fn stood(oven: &Oven) -> bool {
    let _ = oven;
    true
}

macro_rules! handed {
    ($name:ident) => {
        pub fn started() { let _ = $name(&Oven); }
    };
}
";

const BEFORE: &str = "
#[derive(serde::Serialize, serde::Deserialize)]
pub enum Fewer {
    Kept,
    Old,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Grown {
    pub had: u8,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Turned {
    pub had: u8,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Spelled {
    pub had: u8,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Gone {
    pub had: u8,
}

pub mod old {
    #[derive(serde::Serialize, serde::Deserialize)]
    pub struct Moved {
        pub had: u8,
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Same {
    pub had: u8,
}

#[derive(serde::Deserialize)]
pub struct Read {
    pub had: u8,
}

#[derive(serde::Serialize)]
pub struct Written {
    pub had: u8,
}
";

const AFTER: &str = "
#[derive(serde::Serialize, serde::Deserialize)]
pub enum Fewer {
    Kept,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Grown {
    pub had: u8,
    pub more: Option<u8>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Turned {
    pub had: u16,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Spelled {
    #[serde(alias = \"has\")]
    pub had: u8,
}

pub mod new {
    #[derive(serde::Serialize, serde::Deserialize)]
    pub struct Moved {
        pub had: u8,
    }
}

/// It says more of itself.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Same {
    /// And of its field.
    pub had: u8,
    #[serde(skip)]
    pub spared: u8,
}

#[derive(serde::Deserialize)]
pub struct Read {
    pub had: u16,
}

#[derive(serde::Serialize)]
pub struct Written {
    pub had: u16,
}

pub fn lent(oven: &Oven) -> bool {
    let _ = oven;
    true
}

pub fn makes(_oven: Oven) -> Bun {
    Bun
}

pub fn plain(text: &str, all: Vec<Oven>) -> usize {
    let _ = std::process::Command::new(text).spawn();
    text.len() + all.len()
}

pub fn any(any: &impl Heats) -> bool {
    any.heat(&Bun)
}

pub fn wanted(oven: &Oven) -> bool {
    lent(oven)
}

handed!(wanted);

pub fn asks(oven: &dyn Heats, buns: &[Bun]) {
    for bun in buns {
        oven.heat(bun);
    }
}

pub fn asks_by_a_closure(buns: &[Bun]) -> usize {
    buns.iter().map(|bun| Oven.heat(bun)).filter(|hot| *hot).count()
}

pub fn asks_or_fails(buns: &[Bun]) -> std::io::Result<()> {
    for _bun in buns {
        if buns.len() > 9 {
            return Ok(());
        }
        std::process::Command::new(\"gas\").status()?;
    }
    Ok(())
}

pub fn asks_and_keeps(buns: &[Bun]) -> bool {
    let mut last = false;
    for bun in buns {
        last = Oven.heat(bun);
        for at in 0..2 {
            if cool(at) {
                break;
            }
        }
    }
    last
}

pub fn asks_with_its_own_part(buns: &[Bun]) {
    for bun in buns {
        let mut part = cool(1);
        part = part && cool(3);
        Pan::warmer(bun, part);
    }
}

pub fn asks_twice_on_a_line(buns: &[Bun]) {
    for bun in buns {
        Pan::heats_twice(bun);
    }
}

pub async fn asks_and_waits(buns: &[Bun]) {
    for bun in buns {
        Pan::boil(bun).await;
    }
}

pub fn asks_ahead(buns: &[Bun]) -> Vec<(impl Future, impl Future, impl Future)> {
    buns.iter().map(|bun| (Pan::boil(bun), Pan::simmer(bun), Pan::stew(bun))).collect()
}

pub fn asks_or_says_why(buns: &[Bun]) -> Result<(), u8> {
    for bun in buns {
        if !Oven.heat(bun) {
            return Err(1);
        }
    }
    Ok(())
}

pub fn asks_by_a_socket(names: &[String]) {
    for name in names {
        tokio::net::unix::UnixStream::connect(name);
    }
    for name in names {
        tokio::net::tcp::TcpStream::connect(name);
    }
}

pub fn asks_until(buns: &[Bun]) {
    for bun in buns {
        if Oven.heat(bun) {
            break;
        }
    }
}

pub fn asks_for_one(buns: &[Bun]) -> bool {
    for bun in buns {
        if Oven.heat(bun) {
            return true;
        }
    }
    false
}

pub fn asks_in_its_answer(buns: &[Bun]) -> bool {
    for bun in buns {
        if cool(1) {
            continue;
        }
        return match cool(2) {
            true => false,
            false => Oven.heat(bun),
        };
    }
    false
}

pub fn asks_after_the_last(buns: &[Bun]) -> bool {
    let mut last = false;
    for bun in buns {
        last = Pan::warmer(bun, last);
    }
    last
}

pub fn asks_for_a_reason(buns: &[Bun]) {
    // The oven takes one at a time.
    for bun in buns {
        // The oven takes one at a time.
        Oven.heat(bun);
    }
}

pub fn asks_what_may_be_kept(buns: &[Bun]) {
    for bun in buns {
        Pan::kept_by_an_end(bun);
        Pan::kept_by_a_branch(bun);
        Pan::kept_by_a_closure(bun);
        Pan::kept_by_a_loop(bun, 0);
    }
}

struct Pan;

impl Pan {
    async fn boil(bun: &Bun) -> bool {
        Oven.heat(bun)
    }

    fn simmer(bun: &Bun) -> impl Future<Output = bool> {
        Pan::boil(bun)
    }

    fn stew(bun: &Bun) -> std::pin::Pin<Box<dyn Future<Output = bool> + '_>> {
        Box::pin(Pan::boil(bun))
    }

    fn warmer(bun: &Bun, last: bool) -> bool {
        Oven.heat(bun) || last
    }

    fn heats_twice(bun: &Bun) -> [bool; 2] {
        [cool(1) && Oven.heat(bun), Oven.heat(bun)]
    }

    fn kept_by_an_end(bun: &Bun) -> bool {
        if cool(1) {
            return true;
        }
        Oven.heat(bun)
    }

    fn kept_by_a_branch(bun: &Bun) -> bool {
        match cool(1) {
            true => true,
            false => cool(2) || Oven.heat(bun),
        }
    }

    fn kept_by_a_closure(bun: &Bun) -> bool {
        Some(true).unwrap_or_else(|| Oven.heat(bun))
    }

    fn kept_by_a_loop(bun: &Bun, times: u8) {
        for _ in 0..times {
            Oven.heat(bun);
        }
    }
}

pub fn asks_before_its_closure(buns: &[Bun]) {
    static LOW: u8 = 1;
    let is_raw = |_: &Bun| cool(1);
    Oven.heat(&Bun);
    for bun in buns {
        is_raw(bun);
    }
    for _bun in buns {
        cool(LOW);
    }
}

pub fn asks_nobody(buns: &[Bun], bun: &Bun) {
    for _ in buns {
        Oven.heat(bun);
    }
    for _some in 0..3 {
        Oven.heat(bun);
    }
    for bun in [Bun, Bun] {
        Oven.heat(&bun);
    }
    for (at, _bun) in buns.iter().enumerate() {
        cool(at as u8);
    }
    let _ = buns.first().map(|bun| Oven.heat(bun));
}

pub fn deep(all: &[Vec<Vec<Vec<Vec<u8>>>>]) {
    for one in all {
        for one in one {
            for one in one {
                for one in one {
                    for one in one {
                        cool(*one);
                    }
                }
            }
        }
    }
}

pub mod shelves {
    pub struct Shelf;

    impl Shelf {
        pub fn four(all: &[Vec<u8>]) {
            for one in all {
                for one in one {
                    if cool(*one) {
                        cool(1);
                    } else {
                        cool(2);
                    }
                }
            }
        }

        pub fn five(all: &[Vec<Vec<u8>>]) {
            for one in all {
                for one in one {
                    for one in one {
                        if cool(*one) {
                            cool(1);
                        } else if cool(3) {
                            cool(2);
                        } else {
                            cool(3);
                        }
                    }
                }
            }
        }
    }

    fn cool(_: u8) -> bool {
        true
    }
}
";

/// Lines that say the same in two files.
const BLOCK: &str = "    let mut sum = first + 1;
    sum += second * 2;
    sum += first * 3 + second;
    sum -= second * 4 - first;
    sum += first * 5 + second * 5;
    sum -= second * 6;
    sum += first * 7 + second;
    sum -= second * 8 - first;
    sum += first * 9;
    sum -= second * 10;
";

/// A trait whose methods have long signatures.
const LONG_HEADS: &str = "
pub trait Bakes {
    fn mixes(
        first: i64,
        second: i64,
        third: i64,
        fourth: i64,
    ) -> i64;
    fn rests(
        first: i64,
        second: i64,
        third: i64,
        fourth: i64,
    ) -> i64;
    fn kneads(first: i64, second: i64, third: i64) -> i64;
}
";

/// A type of that trait, which does its own in one method.
const BAKES: &str = "
pub struct NAME;

impl Bakes for NAME {
    fn mixes(
        first: i64,
        second: i64,
        third: i64,
        fourth: i64,
    ) -> i64 {
        first + second + third + fourth
    }
    fn rests(
        first: i64,
        second: i64,
        third: i64,
        fourth: i64,
    ) -> i64 {
        first * second * third * fourth
    }
    fn kneads(first: i64, second: i64, third: i64) -> i64 {
        KNEADS
    }
}
";

/// A library that the program uses through another.
const COAL: &str = "pub fn burns() {}\n";

/// A library that no program uses. It starts a thread itself, and stands in for a type of the program's.
const TRAY: &str = "pub struct Stand;

impl oven::Heats for Stand {
    fn heat(&self, _: &oven::Bun) -> bool {
        true
    }
}

pub fn warm() {
    std::thread::spawn(hold);
}

fn hold() {}
";

pub(crate) const MANIFEST: &str =
    "[package]\nname = \"NAME\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";

/// The indexes before the change and after it.
static TWO: LazyLock<[Index; 2]> = LazyLock::new(|| compiled().expect("both compile"));

/// Constants in a file that a change leaves alone.
const KEPT: &str = "pub const FLOUR: &str = \"rye/whole\";
pub const SALTS: [&str; 2] = [\"sea\", \"rock\"];
pub const MOST: u32 = 4096;
pub const MOST_LOAVES: u32 = 1_200;
pub const STATE: &str = \"state\";
pub const SHORT: &str = \"a/b\";
pub const PATHS: &str = concat!(\"rye/\", \"bread\");
pub const BAKER: &[u8] = b\"baker\";
pub const MILLERS: [&str; 1] = [\"miller\"];
";

/// Those of the file beside it, before the change and after it.
const WORTH: &str = "pub const STOOD: &str = \"rye/whole\";
pub const MOVES: &str = \"oats/whole\";
";
const WORTHS: &str = "pub const STOOD: &str = \"rye/whole\";
pub const MOVED: &str = \"oats/whole\";
pub const GRAIN: &str = \"rye/whole\";
pub static BOTH: [&str; 2] = [
    \"sea\", // And none of it from a lake.
    \"rock\",
];
pub struct Shelf;
impl Shelf {
    pub const MOST: u32 = 4096;
    pub const MOST_LOAVES: u32 = 1200;
}
pub const STATE: &str = \"state\";
pub const TINY: &str = \"a/b\";
pub const FIRST: &str = \"malt/dark\";
pub const SECOND: &str = \"malt/dark\";
pub const PATH: &str = concat!(\"rye/\", \"bread\");
pub const OWNER: &[u8] = b\"baker\";
pub const GUESTS: [&str; 1] = [\"miller\"];
pub trait Named {
    const NAME: &str;
}
impl Named for Shelf {
    const NAME: &str = \"rye/whole\";
}
#[cfg(test)]
mod samples {
    pub const SAMPLE: &str = \"rye/whole\";
}
";

fn compiled() -> Outcome<[Index; 2]> {
    let package = |name: &str, more: &str| MANIFEST.replace("NAME", name) + more;
    let count = |name: &str| {
        format!("pub fn {name}(first: i64, second: i64) -> i64 {{\n{BLOCK}    sum\n}}\n")
    };
    let third = count("third");
    let of = |text: &str| {
        format!(
            "pub mod count;\npub mod also; pub mod kept; pub mod worth;\n{third}{STOOD}{text}"
        )
    };
    let twice = |name: &str| count(name).replace("sum", "whole");
    let bakes =
        |name: &str, kneads: &str| BAKES.replace("NAME", name).replace("KNEADS", kneads);
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\nmembers = [\"oven\", \"shop\", \"tray\", \"rack\", \"coal\"]\nexclude = [\"serde\", \"serde_derive\", \"tokio\"]\nresolver = \"3\"\n",
        ),
        (
            "serde/Cargo.toml",
            &package(
                "serde",
                "[dependencies]\nserde_derive = { path = \"../serde_derive\" }\n",
            ),
        ),
        ("serde/src/lib.rs", SERDE),
        ("tokio/Cargo.toml", &package("tokio", "")),
        ("tokio/src/lib.rs", TOKIO),
        (
            "serde_derive/Cargo.toml",
            &package("serde_derive", "[lib]\nproc-macro = true\n"),
        ),
        ("serde_derive/src/lib.rs", SERDE_DERIVE),
        (
            "oven/Cargo.toml",
            &package(
                "oven",
                "[dependencies]\ncoal = { path = \"../coal\" }\n[features]\ndefault = [\"test-helpers\"]\ntest-helpers = []\n",
            ),
        ),
        ("oven/src/lib.rs", &[OVEN, COOLED].concat()),
        (
            "shop/Cargo.toml",
            &package(
                "shop",
                "[dependencies]\noven = { path = \"../oven\" }\nserde = { path = \"../serde\" }\ntokio = { path = \"../tokio\" }\n",
            ),
        ),
        ("coal/Cargo.toml", &package("coal", "")),
        ("coal/src/lib.rs", COAL),
        ("build.rs", "fn main() {}\n"),
        ("src/lib.rs", "pub fn first() {}\n"),
        (
            "tray/Cargo.toml",
            &package("tray", "[dependencies]\noven = { path = \"../oven\" }\n"),
        ),
        ("tray/src/lib.rs", TRAY),
        (
            "rack/Cargo.toml",
            &package("rack", "[dependencies]\ntray = { path = \"../tray\" }\n"),
        ),
        (
            "rack/src/lib.rs",
            "pub fn holds() {\n    tray::warm();\n}\n",
        ),
        (
            "shop/src/count.rs",
            &(count("one")
                + LONG_HEADS
                + &bakes("Rye", "first")
                + &bakes("Crumb", "third")),
        ),
        ("shop/src/also.rs", ""),
        ("shop/src/kept.rs", KEPT),
        ("shop/src/worth.rs", WORTH),
        (
            "shop/src/main.rs",
            "fn main() {\n    shop::stood(&oven::Oven);\n}\n",
        ),
        ("shop/src/lib.rs", &of(BEFORE)),
    ])?;
    let before = program.indexed()?;
    program.write("shop/src/lib.rs", &of(&(AFTER.to_owned() + &twice("here"))))?;
    program.write(
        "shop/src/also.rs",
        &(count("other")
            + &twice("there")
            + "use crate::count::Bakes;\n"
            + &bakes("Oat", "second")
            + &bakes("Crumb", "third")),
    )?;
    program.write("shop/src/worth.rs", WORTHS)?;
    program.write("oven/src/lib.rs", &[OVEN, COOLS].concat())?;
    program.write("tray/src/lib.rs", &format!("{TRAY}pub fn cool() {{}}\n"))?;
    program.write("coal/src/lib.rs", &format!("{COAL}pub fn ash() {{}}\n"))?;
    program.write("src/lib.rs", "pub fn first() {}\npub fn second() {}\n")?;
    Ok([before, program.indexed()?])
}

/// What `lint` finds in the change, a sentence each.
fn brings(lint: &str) -> Vec<String> {
    let [before, after] = &*TWO;
    let touched =
        BTreeSet::from(["shop/src/lib.rs", "shop/src/also.rs", "shop/src/worth.rs"]);
    let finds = after
        .brings(before, &touched)
        .expect("our clippy made both");
    let finds = finds.into_iter().filter(|find| find.lint == lint);
    finds.map(|find| find.says).collect()
}

/// Breaks: name a function that stood, one that makes a value of another, one that takes plain data or any type, or one that
/// a macro gets by its name.
#[test]
fn a_new_function_that_belongs_on_a_type_is_named() {
    assert_eq!(
        brings("free-function"),
        [
            "fn lent belongs on Oven: make it a method, or a trait's where the type is another crate's"
        ]
    );
}

/// Breaks: say nothing of a kind, a field, a field's type or an attribute of serde that changed, or of a type that is gone; or ask
/// about one that moved, about a comment or a field that serde skips, or about a type that is written alone or read alone.
#[test]
fn a_saved_type_that_changed_or_went_is_asked_about() {
    assert_eq!(
        brings("stored-form"),
        [
            "the saved type `Fewer` changed",
            "the saved type `Grown` changed",
            "the saved type `Turned` changed",
            "the saved type `Spelled` changed",
            "the saved type `Gone` is gone",
        ]
    );
}

/// Breaks: leave out what asks in another crate or by its trait, a closure that runs for each item, or a loop that an error
/// alone ends, that ends before it asks, that only keeps the answer, that gives the ask a variable of its own, whose inner loop
/// ends below the ask, whose function asks both behind a condition and without one, or that has a comment above it. Or take a range, a list in the code, an `Option` or a
/// loop that passes its items over for one; ask where nothing waits for the answer, whatever future it is, where the socket is one of this machine, where it ends the loop or goes into the
/// next ask, where the answer may be there already or a loop inside asks, or where a closure or a `static` is used whose function asks.
#[test]
fn a_loop_that_asks_for_each_item_is_named_with_the_way_to_what_asks() {
    assert_eq!(
        brings("ask-in-loop"),
        [
            "a loop in `asks` calls `heat` once for each item, which asks through `Command::status`",
            "a loop in `asks_by_a_closure` calls `heat` once for each item, which asks through `Command::status`",
            "a loop in `asks_or_fails` calls `status` once for each item",
            "a loop in `asks_and_keeps` calls `heat` once for each item, which asks through `Command::status`",
            "a loop in `asks_with_its_own_part` calls `warmer` once for each item, which asks through `heat` > `Command::status`",
            "a loop in `asks_twice_on_a_line` calls `heats_twice` once for each item, which asks through `heat` > `Command::status`",
            "a loop in `asks_and_waits` calls `boil` once for each item, which asks through `heat` > `Command::status`",
            "a loop in `asks_or_says_why` calls `heat` once for each item, which asks through `Command::status`",
            "a loop in `asks_by_a_socket` calls `connect` once for each item",
            "a loop in `asks_for_a_reason` calls `heat` once for each item, which asks through `Command::status`",
        ]
    );
}

/// Break: name what starts one through another function.
#[test]
fn a_function_that_starts_a_program_itself_is_named() {
    assert_eq!(
        brings("program-start"),
        [
            "`plain` starts a program by `Command::spawn`",
            "`asks_or_fails` starts a program by `Command::status`",
        ]
    );
}

/// Breaks: count a block too few or too many, or name the ones inside the outermost.
#[test]
fn a_block_that_stands_too_deep_is_named_once() {
    assert_eq!(
        brings("nested-deep"),
        [
            "a block in `deep` stands more than 4 levels deep",
            "a block in `five` stands more than 4 levels deep, and so do 2 more",
        ]
    );
    assert_eq!(
        brings("nested-too-deep"),
        ["a block in `deep` stands more than 5 levels deep"]
    );
}

/// The block stands in a file that the change leaves alone and in one that it touches elsewhere. Breaks: name one of the two
/// alone; ask at both places about a block that the change writes in two files; name the block that stood too, or one of fewer lines; or count the
/// signatures that a trait gives, of single methods or of a whole `impl`.
#[test]
fn a_block_that_the_change_copies_is_named_with_each_other_one() {
    assert_eq!(
        brings("copied-block"),
        [
            "11 lines stand at shop/src/count.rs:2 and shop/src/lib.rs:4 too",
            "11 lines stand at shop/src/lib.rs:359 too",
        ]
    );
}

/// Breaks: read no list, `static` or constant of a type, or a list as another one where its lines are broken otherwise; ask at
/// both of two that the change brings; ask about one that stood, that got another name, that a trait names or a test has; or
/// take a number, a single word or a short text for the same by its value alone, or a number by a name of one word.
#[test]
fn a_value_that_the_change_writes_a_second_time_is_named_with_the_first() {
    assert_eq!(
        brings("value-written-twice"),
        [
            "`GRAIN` is `\"rye/whole\"`, and so is `FLOUR` at shop/src/kept.rs:1",
            "`BOTH` is `[\"sea\", \"rock\"]`, and so is `SALTS` at shop/src/kept.rs:2",
            "`Shelf::MOST_LOAVES` is `1200`, and so is `MOST_LOAVES` at shop/src/kept.rs:4",
            "`SECOND` is `\"malt/dark\"`, and so is `FIRST` at shop/src/worth.rs:15",
        ]
    );
}

/// `size` stands in a file that this names as left alone. Breaks: name `below`, whose caller nobody calls, or `given`, which the derive of a type inside a function calls; take a test or
/// the function itself for a caller; name `idle`, which nobody called before either, though no program used its library
/// then; read no attribute; name what a trait asks for; or name what stands in a library that no program calls, where that
/// library starts a thread, stands in for a type of the program's or another such library calls it; or pass over `ash`, whose library the
/// program uses through another.
#[test]
fn what_nothing_outside_tests_calls_is_named() {
    let [before, after] = &*TWO;
    let finds = after.brings(before, &BTreeSet::new());
    let finds = finds.expect("our clippy made both").into_iter();
    let uncalled = finds.filter(|find| find.lint == "no-caller");
    let (of_oven, others): (Vec<_>, Vec<_>) =
        uncalled.partition(|find| find.file == "oven/src/lib.rs");
    let others = others.iter().filter(|find| !find.file.starts_with("shop/"));
    assert_eq!(
        others.map(|find| &*find.says).collect::<Vec<_>>(),
        ["nothing outside tests calls the new `ash`"]
    );
    assert_eq!(
        of_oven
            .into_iter()
            .map(|find| find.says)
            .collect::<Vec<_>>(),
        [
            "the change takes the last caller of `size` outside tests",
            "nothing outside tests calls the new `lonely`",
            "nothing outside tests calls the new `again`",
            "nothing outside tests calls the new `tested`",
        ]
    );
}

/// Breaks: name a build script as a file that no compiler read, below the repository's folder or beside another language
/// too; read it and leave out what the lints find there, a block that it has from a crate or a type that it stores; or tell what stands in the
/// build script of a package that is no member.
#[test]
fn a_build_script_is_read() -> Outcome {
    const SCRIPT: &str = "struct Cup(u8);\n\nfn main() {\n    Cup(1);\n}\n";
    const EMPTIES: &str = "\nfn empties(cup: &Cup) -> bool {\n    cup.0 == 0\n}\n";
    let sums: String = (1..13)
        .map(|n| format!("    let b{n} = a * {n} + {n};\n    drop(b{n});\n"))
        .collect();
    let package = |name: &str, more: &str| MANIFEST.replace("NAME", name) + more;
    let fired = |fields: &str| {
        format!(
            "\n#[derive(serde::Serialize, serde::Deserialize)]\nstruct Fired {{ {fields} }}\n"
        )
    };
    let program = Program::below(
        "kiln",
        &[
            (
                "kiln/Cargo.toml",
                &package(
                    "kiln",
                    "[dependencies]\ncopied = { path = \"copied\" }\n\n\
                 [build-dependencies]\nserde = { path = \"serde\" }\n\n\
                 [workspace]\nexclude = [\"copied\", \"serde\", \"serde_derive\"]\n",
                ),
            ),
            (
                "kiln/src/lib.rs",
                &format!("pub fn first(a: u32) {{\n{sums}}}\n"),
            ),
            ("kiln/build.rs", &format!("{SCRIPT}{}", fired("heat: u32"))),
            (
                "kiln/serde/Cargo.toml",
                &package(
                    "serde",
                    "[dependencies]\nserde_derive = { path = \"../serde_derive\" }\n",
                ),
            ),
            ("kiln/serde/src/lib.rs", SERDE),
            (
                "kiln/serde_derive/Cargo.toml",
                &package("serde_derive", "[lib]\nproc-macro = true\n"),
            ),
            ("kiln/serde_derive/src/lib.rs", SERDE_DERIVE),
            ("kiln/copied/Cargo.toml", &package("copied", "")),
            ("kiln/copied/src/lib.rs", ""),
            ("kiln/copied/build.rs", SCRIPT),
            ("package.json", "{}"),
            ("page.ts", "1\n"),
        ],
    )?;
    let place = Place::that_writes(
        "{\"symbols\":[],\"files\":[],\"finds\":[],\"unread\":[],\"broken\":[]}",
    )?;
    let base = program.indexed_with(place.path())?;
    let copied = SCRIPT.replace("Cup(1);", "empties(&Cup(1));") + EMPTIES;
    program.write("kiln/copied/build.rs", &copied)?;
    let a_block = format!("{copied}\nconst _: fn(u32) = |a| {{\n{sums}}};\n");
    let refired = fired("heat: u32, at: u32");
    program.write("kiln/build.rs", &format!("{a_block}{refired}"))?;
    let head = program.indexed_with(place.path())?;

    let state = tempfile::tempdir()?;
    let shelf = Shelf::of(state.path(), &"a/kiln".parse()?);
    shelf.keep(&base, None)?;
    shelf.keep(&head, None)?;
    let asked = Asked {
        clone: program.path(),
        base: base.commit().clone(),
        head: head.commit().clone(),
    };
    let brings = |touched: &[&str]| -> Outcome<_> {
        let touched = touched.iter().copied().collect();
        let brought = shelf.brings(&asked, &touched, &System::default())?;
        let Brought::Looked { finds, unread, .. } = brought else {
            return Err(format!("{brought:?}").into());
        };
        let finds: Vec<_> = finds
            .into_iter()
            .map(|find| (find.file, find.lint, find.line))
            .collect();
        Ok((finds, unread))
    };
    let (finds, unread) = brings(&["kiln/build.rs"])?;
    assert_eq!(unread, BTreeMap::new());
    let of = |lint: &str, line| ("kiln/build.rs".to_owned(), lint.to_owned(), line);
    assert_eq!(finds, [of("free-function", 7), of("copied-block", 12)]);
    let (finds, _) = brings(&["kiln/copied/build.rs"])?;
    assert_eq!(finds, [], "it is no member");
    Ok(())
}

/// Break: tell what stands in a file that the change leaves alone.
#[test]
fn a_file_that_the_change_leaves_alone_brings_nothing() {
    let [before, after] = &*TWO;
    let finds = after.brings(before, &BTreeSet::from(["oven/Cargo.toml"]));
    let mut finds = finds.expect("our clippy made both");
    finds.retain(|find| find.lint != "no-caller");
    assert_eq!(finds, []);
}

/// Breaks: hand on what a lint says at any length, or with signs that move the cursor of who reads it: the build of a
/// stranger's head writes it.
#[test]
fn what_a_lint_says_is_cut() -> Outcome {
    let index = |finds: &str| {
        let commit = "a".repeat(40);
        let text = format!(
            r#"{{"commit":"{commit}","items":[],
                "lints":{{"finds":[{finds}],"copies":[],"uncalled":[]}}}}"#
        );
        Index::read(text.as_bytes())
    };
    let long = "a".repeat(5000);
    let find = format!(
        r#"{{"file":"src/lib.rs","line":1,"lint":"free-function","key":"{long}","says":"\u001b[2K\n{long}"}}"#
    );
    let finds = index(&find)?.brings(&index("")?, &BTreeSet::from(["src/lib.rs"]));
    let finds = finds.ok_or("both have lints")?;
    let [find] = finds.as_slice() else {
        return Err(format!("one find: {finds:?}").into());
    };
    assert_eq!(find.says, format!("[2K {}", "a".repeat(996)));
    assert_eq!(find.key.len(), 1000);
    Ok(())
}

/// What the lints say of a change that they looked at.
struct Seen {
    /// Each find by its lint and its key.
    finds: Vec<(String, String)>,
    unread: BTreeMap<String, Unseen>,
    before: BTreeMap<String, String>,
    fault: Option<String>,
}

impl Seen {
    fn of(brought: Brought) -> Outcome<Seen> {
        match brought {
            Brought::Looked {
                finds,
                unread,
                before,
                fault,
            } => Ok(Seen {
                finds: finds
                    .into_iter()
                    .map(|find| (find.lint, find.key))
                    .collect(),
                unread,
                before,
                fault,
            }),
            other => Err(format!("{other:?}").into()),
        }
    }
}

/// A function `name` with a block that stands too deep.
fn deep(name: &str) -> String {
    let (opens, ends) = ("if a { ".repeat(6), "} ".repeat(6));
    format!("pub fn {name}(a: bool) {{ {opens}drop(a); {ends}}}\n")
}

/// Breaks: know a function that moved by how many deep blocks it has, so that one which loses one on its way is taken for new;
/// or by its place among those of its name in the file.
#[test]
fn a_function_that_moves_is_no_new_find() -> Outcome {
    let deep_times = |blocks: usize| {
        let block = format!("{}drop(a); {}\n", "if a { ".repeat(6), "} ".repeat(6));
        format!("pub fn moves(a: bool) {{\n{}}}\n", block.repeat(blocks))
    };
    let (first, second) = (
        deep_times(3),
        format!("pub mod twin {{\n{}}}\n", deep("moves")),
    );
    let both = first.clone() + &second;
    for (stood, stays, stood_there) in [
        (&first, "", ""),
        (&both, &*first, ""),
        (&both, &*second, ""),
        (&first, "", &*second),
    ] {
        let program = Program::of(&[
            ("Cargo.toml", &MANIFEST.replace("NAME", "kiln")),
            ("src/lib.rs", &format!("mod there;\n{stood}")),
            ("src/there.rs", stood_there),
        ])?;
        let before = program.indexed()?;
        program.write("src/lib.rs", &format!("mod there;\n{stays}"))?;
        let there = format!("{}{}{stood_there}", deep_times(2), deep("new"));
        program.write("src/there.rs", &there)?;
        let after = program.indexed()?;
        let touched = BTreeSet::from(["src/lib.rs", "src/there.rs"]);
        let finds = after
            .brings(&before, &touched)
            .expect("our clippy made both");
        for lint in ["nested-deep", "nested-too-deep"] {
            let of_lint = finds.iter().filter(|find| find.lint == lint);
            let keys: Vec<&str> = of_lint.map(|find| find.key.as_str()).collect();
            assert_eq!(keys, ["new"], "{lint} of {stood}");
        }
    }
    Ok(())
}

/// Breaks: find nothing where the code does not compile; take what stood there for new, also in a file for another system or
/// in one that the change leaves alone, whichever of the two commits does not compile; or say that the lints which need
/// types saw it; or take a saved type for gone there.
#[test]
fn what_needs_no_types_is_found_where_the_code_does_not_compile() -> Outcome {
    let copied =
        format!("pub fn apart(first: i64, second: i64) -> i64 {{\n{BLOCK}    sum\n}}\n");
    let whole = format!(
        "#[cfg(windows)]\nmod apart;\nmod left;\n\
         #[derive(serde::Serialize, serde::Deserialize)]\npub struct Saved {{ pub had: u8 }}\n{}{copied}",
        deep("old")
    );
    let package = |name: &str, more: &str| MANIFEST.replace("NAME", name) + more;
    let program = Program::of(&[
        (
            "Cargo.toml",
            &package("kiln", "[dependencies]\nserde = { path = \"serde\" }\n"),
        ),
        (
            "serde/Cargo.toml",
            &package(
                "serde",
                "[dependencies]\nserde_derive = { path = \"../serde_derive\" }\n",
            ),
        ),
        ("serde/src/lib.rs", SERDE),
        (
            "serde_derive/Cargo.toml",
            &package("serde_derive", "[lib]\nproc-macro = true\n"),
        ),
        ("serde_derive/src/lib.rs", SERDE_DERIVE),
        ("src/lib.rs", &whole),
        ("src/apart.rs", &format!("{}{copied}", deep("there"))),
        ("src/left.rs", "pub fn idle() {}\n"),
        ("src/bin/fires.rs", "fn main() {}\n"),
    ])?;
    let compiles = program.indexed()?;
    let broken = format!("{whole}{}pub fn lost(a: Gone) {{}}\n", deep("new"));
    program.write("src/lib.rs", &broken)?;
    let breaks = program.indexed()?;

    let state = tempfile::tempdir()?;
    let shelf = Shelf::of(state.path(), &"a/kiln".parse()?);
    let brought = |base: &Index, head: &Index| -> Outcome<_> {
        shelf.keep(base, None)?;
        shelf.keep(head, Some(base.commit()))?;
        let asked = Asked {
            clone: program.path(),
            base: base.commit().clone(),
            head: head.commit().clone(),
        };
        let touched = BTreeSet::from(["src/lib.rs", "src/apart.rs"]);
        let brought = shelf.brings(&asked, &touched, &System::default())?;
        let seen = Seen::of(brought)?;
        Ok((seen.finds, seen.unread, seen.before, seen.fault))
    };
    let both = ["src/apart.rs", "src/lib.rs"]
        .map(|file| (file.to_owned(), Unseen::ByTypes))
        .into();
    let (finds, unread, before, fault) = brought(&compiles, &breaks)?;
    let deep = ["nested-deep", "nested-too-deep"];
    assert_eq!(finds, deep.map(|lint| (lint.to_owned(), "new".to_owned())));
    assert_eq!(unread, both);
    assert_eq!(before, BTreeMap::new());
    assert!(fault.is_some_and(|why| why.contains("`Gone`")));
    let (finds, unread, before, fault) = brought(&breaks, &compiles)?;
    assert_eq!(finds, []);
    assert_eq!(unread, both);
    assert!(before.keys().eq(both.keys()), "{before:?}");
    let commit = breaks.commit().short_sha();
    for why in before.values() {
        assert!(why.contains(commit) && why.contains("`Gone`"), "{why}");
    }
    assert_eq!(fault, None);
    Ok(())
}

/// Breaks: find nothing in the first code of a repository; take a file for new that stood there unread; blame nobody for what
/// of it can't be read; or say that the names it takes away are not known.
#[test]
fn the_first_code_of_a_repository_is_all_new() -> Outcome {
    let settings =
        "[package]\nname = \"kiln\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let program = Program::of(&[("Cargo.toml", settings), ("src/lib.rs", "")])?;
    let clone = program.path();
    for file in ["Cargo.toml", "Cargo.lock"] {
        std::fs::remove_file(clone.join(file))?;
    }
    std::fs::remove_dir_all(clone.join("src"))?;
    program.write("README.md", "")?;
    program.write("stray.rs", &deep("stood"))?;
    let base: Sha = clone.commit_all("no code").parse()?;
    let nothing = Readers::nothing_at(clone, &base, &System::default());
    assert_eq!(nothing, Some(Why::NoCode));

    program.write("Cargo.toml", settings)?;
    let text = format!("#[path = \"../stray.rs\"]\nmod stray;\n{}", deep("new"));
    program.write("src/lib.rs", &text)?;
    program.write("stray.rs", &format!("{}\n", deep("stood")))?;
    program.lock()?;
    let head = program.indexed()?;
    program.write("src/lib.rs", &format!("{text}pub fn lost(a: Gone) {{}}\n"))?;
    let breaks = program.indexed()?;

    let state = tempfile::tempdir()?;
    let shelf = Shelf::of(state.path(), &"a/kiln".parse()?);
    shelf.keep_none(&base, None, NoIndex::Never(Why::NoCode))?;
    let brought = |head: &Index| -> Outcome<_> {
        shelf.keep(head, Some(&base))?;
        let asked = Asked {
            clone,
            base: base.clone(),
            head: head.commit().clone(),
        };
        let touched = BTreeSet::from(["src/lib.rs", "stray.rs"]);
        let brought = shelf.brings(&asked, &touched, &System::default())?;
        let mut seen = Seen::of(brought)?;
        assert_eq!(seen.before, BTreeMap::new());
        assert_eq!(seen.unread.get("stray.rs"), Some(&Unseen::ByAll));
        seen.finds.retain(|(lint, _)| lint.starts_with("nested"));
        let is_unread = seen.unread.contains_key("src/lib.rs");
        Ok((seen.finds, is_unread, seen.fault))
    };
    let new = ["nested-deep", "nested-too-deep"]
        .map(|lint| (lint.to_owned(), "new".to_owned()));
    assert_eq!(brought(&head)?, (new.to_vec(), false, None));
    let (finds, is_unread, fault) = brought(&breaks)?;
    assert_eq!((finds, is_unread), (new.to_vec(), true));
    assert!(fault.is_some_and(|why| why.contains("`Gone`")));

    let uses = Uses {
        clone,
        base: &base,
        head: head.commit(),
        beside: &[],
        past: &Globs::new(Vec::new())?,
        why_none: None,
    };
    let found = shelf.uses(&uses, &System::default())?;
    assert_eq!(found.not_known, None);
    assert_eq!(found.read, ["src/lib.rs"]);
    Ok(())
}

/// Breaks: read every file by one edition, or miss the one that a package takes from its workspace: a name of an old edition
/// is a word of a later one.
#[test]
fn each_file_is_parsed_by_the_edition_of_its_package() -> Outcome {
    let member = |name: &str, edition: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n{edition}\n")
    };
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"old\", \"own\", \"shared\"]\nresolver = \"2\"\n\n[workspace.package]\nedition = \"2021\"\n",
        ),
        ("old/Cargo.toml", &member("old", "")),
        ("old/src/lib.rs", "pub fn lost(a: Gone) {}\n"),
        ("own/Cargo.toml", &member("own", "edition = \"2024\"")),
        ("own/src/lib.rs", ""),
        (
            "shared/Cargo.toml",
            &member("shared", "edition.workspace = true"),
        ),
        ("shared/src/lib.rs", ""),
    ])?;
    let before = program.indexed()?;
    let files = [
        ("old/src/a.rs", "async"),
        ("own/src/a.rs", "gen"),
        ("shared/src/a.rs", "gen"),
        ("shared/src/b.rs", "async"),
    ];
    for (file, name) in files {
        program.write(file, &deep(name))?;
    }
    let touched = files.iter().map(|(file, _)| *file).collect();
    let finds = program.indexed()?.brings(&before, &touched);
    let found = finds.expect("our clippy made both").into_iter();
    let found: BTreeSet<_> = found.map(|find| find.file).collect();
    let own = ["old/src/a.rs", "shared/src/a.rs"].map(str::to_owned);
    assert_eq!(found, own.into());
    Ok(())
}

/// Breaks: read the constants of code that compiles alone, ask about one of a test by the file's place, or take two long ones
/// for the same that differ at their ends.
#[test]
fn a_value_written_twice_is_found_where_the_crate_does_not_compile() -> Outcome {
    let constant = |name: &str| format!("pub const {name}: &str = \"rye/whole\";\n");
    let long = |name: &str, end: &str| {
        let text = "rye/".repeat(100);
        format!("pub const {name}: &str = \"{text}{end}\";\n")
    };
    let program = Program::of(&[
        ("Cargo.toml", &MANIFEST.replace("NAME", "kiln")),
        ("src/lib.rs", "mod a;\npub fn lost(a: Gone) {}\n"),
        ("src/a.rs", &(constant("FLOUR") + &long("SACKS", "a"))),
    ])?;
    let before = program.indexed()?;
    let more = [constant("GRAIN"), long("OTHERS", "b"), long("BAGS", "a")];
    program.write("src/b.rs", &more.concat())?;
    program.write("tests/c.rs", &constant("SAMPLE"))?;
    let touched = BTreeSet::from(["src/b.rs", "tests/c.rs"]);
    let finds = program.indexed()?.brings(&before, &touched);
    let finds = finds.expect("our clippy made both").into_iter();
    assert_eq!(
        finds.map(|find| find.says).collect::<Vec<_>>(),
        [
            "`GRAIN` is `\"rye/whole\"`, and so is `FLOUR` at src/a.rs:1",
            "`BAGS` is `\"rye/rye/rye/rye/rye/rye/rye/rye/rye/rye`, and so is `SACKS` at src/a.rs:2",
        ]
    );
    Ok(())
}

/// A library and the program that uses it, each with code for a system that no build here is for.
const KIT: &str = "
macro_rules! entry { ($name:ident) => {}; }

pub fn begins() {}

#[cfg(target_os = \"none\")]
entry!(process);
fn process() {}

#[cfg(target_os = \"none\")]
fn elsewhere() {
    inner();
}
fn inner() {}

pub fn waits() {
    #[cfg(target_os = \"none\")]
    sleeps();
}
fn sleeps() {}

#[cfg(target_os = \"none\")]
mod far;
pub fn from_afar() {}

pub fn for_the_tool() {}

pub fn lonely() {}

#[cfg(target_os = \"none\")]
fn twin() {}
#[cfg(not(target_os = \"none\"))]
fn twin() {}

#[cfg(all(test, target_os = \"none\"))]
fn a_test() {
    tested();
}
fn tested() {}
";
const TOOL: &str = "
fn main() {
    kit::begins();
    kit::waits();
}

#[cfg(target_os = \"none\")]
fn elsewhere() {
    kit::for_the_tool();
}

fn process() {}
";

/// What the lint for uncalled code says where a change writes [`KIT`] and [`TOOL`], beside the files `more`.
fn uncalled(more: &[(&str, &str)]) -> Outcome<Vec<String>> {
    let package = |name: &str, more: &str| MANIFEST.replace("NAME", name) + more;
    let uses = "[dependencies]\nkit = { path = \"../kit\" }\n";
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"kit\", \"tool\"]\nresolver = \"3\"\n",
        ),
        ("kit/Cargo.toml", &package("kit", "")),
        ("kit/src/lib.rs", "pub fn begins() {}\n"),
        ("tool/Cargo.toml", &package("tool", uses)),
        ("tool/src/main.rs", "fn main() {\n    kit::begins();\n}\n"),
    ])?;
    let before = program.indexed()?;
    let files = [("kit/src/lib.rs", KIT), ("tool/src/main.rs", TOOL)];
    for (file, text) in files.iter().chain(more) {
        program.write(file, text)?;
    }
    let touched = BTreeSet::from(files.map(|(file, _)| file));
    let finds = program.indexed()?.brings(&before, &touched);
    let finds = finds.expect("our clippy made both").into_iter();
    Ok(finds
        .filter(|find| find.lint == "no-caller")
        .map(|find| format!("{} {}", find.file, find.key))
        .collect())
}

/// Breaks: ask about a function that code under a `cfg` which is off names, in a macro, a function, a statement, a module or a
/// module of that, or in a package that uses this one; or pass over one that such code only declares, that a test alone names,
/// or that another package can't mean.
#[test]
fn what_another_build_calls_is_not_asked_about() -> Outcome {
    let far = [
        ("kit/src/far.rs", "mod below;\n"),
        (
            "kit/src/far/below.rs",
            "fn calls() {\n    crate::from_afar();\n}\n",
        ),
    ];
    assert_eq!(
        uncalled(&far)?,
        [
            "kit/src/lib.rs lonely",
            "kit/src/lib.rs twin",
            "kit/src/lib.rs tested",
            "tool/src/main.rs process"
        ]
    );
    Ok(())
}

/// Break: let a file of one package that is too large to read keep the functions of another from being asked about.
#[test]
fn too_much_text_silences_its_own_package_alone() -> Outcome {
    let far = format!("//{}\n", "a".repeat(65 << 20));
    assert_eq!(
        uncalled(&[("kit/src/far.rs", &far)])?,
        ["tool/src/main.rs process"]
    );
    Ok(())
}

/// Break: give no index of what compiles, where the manifests are more than is read for the rest.
#[test]
fn manifests_that_take_too_much_leave_what_compiles() -> Outcome {
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[package]\nname = \"kiln\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
        ("src/lib.rs", "pub fn fires() {}\n"),
        ("src/apart.rs", "pub fn apart() {}\n"),
    ])?;
    let long = "#".repeat(8 << 20);
    for one in 0..9 {
        program.write(&format!("held/{one}/Cargo.toml"), &long)?;
    }
    let index = String::from_utf8(program.indexed()?.written()?)?;
    assert!(index.contains("fires"), "{index}");
    assert!(
        index.contains("its manifests take more than 64 MB"),
        "{index}"
    );
    Ok(())
}

/// The function `name`, of twelve lines.
fn long(name: &str) -> String {
    let lines = (0..10)
        .map(|n| format!("    let part{n} = price(rows[{n}], {n}) * share({n});\n"));
    format!("fn {name}() {{\n{}}}\n", lines.collect::<String>())
}

/// Breaks: give each of many equal blocks a list of the others; or leave out how many more there are.
#[test]
fn equal_blocks_share_one_list_of_their_places() -> Outcome {
    const TIMES: usize = 300;
    let manifest = "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n";
    let program = Program::of(&[
        ("Cargo.toml", manifest),
        ("src/lib.rs", ""),
        ("src/apart.rs", ""),
    ])?;
    let before = program.indexed()?;
    program.write("src/apart.rs", &long("same").repeat(TIMES))?;
    let after = program.indexed()?;
    let written = String::from_utf8(after.written()?)?;
    let copies = written.split_once(r#""copies":"#).ok_or("no copies")?.1;
    let places = copies.matches(r#""file":"src/apart.rs""#).count();
    assert_eq!(places, 2 * TIMES, "each block, and its place in the list");
    let finds = after.brings(&before, &BTreeSet::from(["src/apart.rs"]));
    let finds = finds.ok_or("our clippy made both")?.into_iter();
    let says: Vec<String> = finds
        .filter(|find| find.lint == "copied-block")
        .map(|find| find.says)
        .collect();
    let [says] = says.as_slice() else {
        return Err(format!("one question: {says:?}").into());
    };
    let first = "12 lines stand at src/apart.rs:13, src/apart.rs:25, ";
    assert!(says.starts_with(first), "{says}");
    let told = says.split(';').next().unwrap_or_default();
    assert!(told.ends_with(" and 287 more too"), "{says}");
    Ok(())
}

/// Breaks: pass over each block between two files that shared one before; ask about a shared block that an edit cuts in two or
/// changes in both files; or ask where one went.
#[test]
fn a_second_block_between_two_files_is_asked_about() -> Outcome {
    let body = |calls: &[&str]| {
        let lines = calls.iter().flat_map(|call| {
            (0..12).map(move |n| {
                format!("    let part{n} = {call}(rows[{n}], {n}) * share({n});\n")
            })
        });
        lines.collect::<String>()
    };
    let function =
        |name: &str, calls: &[&str]| format!("fn {name}() {{\n{}}}\n", body(calls));
    let first = function("first", &["price", "cost"]);
    let second = function("second", &["weigh"]);
    // In another order than in the first file, or they were one block.
    let other = format!("{second}{first}");
    let manifest = "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n";
    let program = Program::of(&[
        ("Cargo.toml", manifest),
        ("src/lib.rs", ""),
        ("src/one.rs", &first),
        ("src/other.rs", &other),
    ])?;
    let before = program.indexed()?;
    let asked = |one: &str, other: &str| -> Outcome<Vec<String>> {
        program.write("src/one.rs", one)?;
        program.write("src/other.rs", other)?;
        let finds = program
            .indexed()?
            .brings(&before, &BTreeSet::from(["src/one.rs"]));
        let finds = finds.ok_or("our clippy made both")?.into_iter();
        let copied = finds.filter(|find| find.lint == "copied-block");
        Ok(copied.map(|find| find.says).collect())
    };
    assert_eq!(
        asked(&format!("{first}{second}"), &other)?,
        ["14 lines stand at src/other.rs:1 too"]
    );
    let none: [&str; 0] = [];
    let cut = first.replacen("cost(rows[0], 0)", "cost(rows[0], 7)", 1);
    assert_ne!(cut, first);
    assert_eq!(asked(&cut, &other)?, none, "cut in two");
    let edited = function("first", &["price", "charge"]);
    assert_eq!(asked(&edited, &edited)?, none, "edited in both");
    assert_eq!(asked(&second, &other)?, none, "another in its place");
    Ok(())
}

/// Break: count what each two files share, asked or not: thousands of small files that are alike would take minutes and all
/// memory.
#[test]
fn only_the_files_of_a_new_block_are_asked_what_they_share() -> Outcome {
    const FILES: usize = 30;
    let manifest = "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n";
    let program = Program::of(&[("Cargo.toml", manifest), ("src/lib.rs", "")])?;
    let (same, fresh) = (long("same"), long("fresh").replace("price", "weigh"));
    for one in 1..FILES {
        program.write(&format!("src/like/{one}.rs"), &same)?;
    }
    // In another order than in the first file, or they were one block.
    program.write("src/other.rs", &format!("{fresh}{same}"))?;
    program.write("src/one.rs", &same)?;
    let before = program.indexed()?;
    program.write("src/one.rs", &format!("{same}{fresh}"))?;
    let after = program.indexed()?;
    let (finds, traced) = Warnings::at(Level::TRACE, || {
        after.brings(&before, &BTreeSet::from(["src/one.rs"]))
    });
    let finds = finds.ok_or("our clippy made both")?.into_iter();
    let copied = finds.filter(|find| find.lint == "copied-block");
    let says: Vec<String> = copied.map(|find| find.says).collect();
    assert_eq!(says, ["12 lines stand at src/other.rs:1 too"]);
    let counted = traced
        .lines()
        .filter(|line| line.contains("what two files share is counted"));
    let (of_the_two, of_others): (Vec<&str>, Vec<&str>) =
        counted.partition(|line| !line.contains("src/like/"));
    assert!(!of_the_two.is_empty(), "the counts are told: {traced}");
    assert_eq!(of_others, [""; 0]);
    Ok(())
}

/// Breaks: take a block for a new copy where the other file stood before the change, and nobody had read it then; or miss a
/// copy of one that was read.
#[test]
fn a_copy_of_what_nobody_had_read_is_none() -> Outcome {
    let index = |known: &str, copies: &str| {
        let commit = "a".repeat(40);
        let text = format!(
            r#"{{"commit":"{commit}","items":[],"files":["src/lib.rs"{known}],
                "lints":{{"finds":[],"copies":[{copies}],"uncalled":[]}}}}"#
        );
        Index::read(text.as_bytes())
    };
    let copy = r#"{"mark":7,"words":64,"stands":[{"file":"src/apart.rs","line":3},{"file":"src/lib.rs","line":1}],
        "blocks":[{"file":"src/lib.rs","first":1,"lines":12}]}"#;
    let after = index("", copy)?;
    let touched = BTreeSet::from(["src/lib.rs"]);
    let count = |before: &Index| after.brings(before, &touched).map(|finds| finds.len());
    assert_eq!(count(&index("", "")?), Some(0));
    assert_eq!(count(&index(r#","src/apart.rs""#, "")?), Some(1));
    Ok(())
}

/// Breaks: ask about a copy that is shorter than the set number of words; or take one of just that many for shorter.
#[test]
fn a_copy_is_asked_about_from_the_set_number_of_words_on() -> Outcome {
    let index = |copies: &str| {
        let commit = "a".repeat(40);
        let text = format!(
            r#"{{"commit":"{commit}","items":[],"files":["src/lib.rs","src/apart.rs"],
                "lints":{{"finds":[],"copies":[{copies}],"uncalled":[]}}}}"#
        );
        Index::read(text.as_bytes())
    };
    let copy = r#"{"mark":7,"words":64,"stands":[{"file":"src/apart.rs","line":3},{"file":"src/lib.rs","line":1}],
        "blocks":[{"file":"src/lib.rs","first":1,"lines":12}]}"#;
    let (before, after) = (index("")?, index(copy)?);
    let files = BTreeSet::from(["src/lib.rs"]);
    let count = |words| {
        let touched = Touched {
            words,
            ..Touched::from(&files)
        };
        after.brings(&before, touched).map(|finds| finds.len())
    };
    assert_eq!([50, 64, 65].map(count), [Some(1), Some(1), Some(0)]);
    Ok(())
}
