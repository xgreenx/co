//! Which changes of stored data a program is asked about: none that no other version reads, and none that a test shows.

mod moved;
mod wide;

use crate::{
    compiled::{
        Outcome,
        Program,
    },
    lints::{
        MANIFEST,
        SERDE,
        SERDE_DERIVE,
    },
};
use co_callers::{
    Find,
    Index,
    SHOWN,
    STORED,
    UNPROVABLE,
};
use co_fixtures::github::Repo as _;
use std::{
    collections::BTreeSet,
    sync::LazyLock,
};

/// The file with the types of the tests.
const TYPES: &str = "src/lib.rs";

/// A program that stores and sends types. `FIELD` stands in each of them.
const SHOP: &str = "
mod digested;

pub trait Route {
    type Ask: serde::Serialize + serde::Deserialize;
}

pub struct Orders;

impl Route for Orders {
    type Ask = Vec<Asked>;
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Asked {
    pub had: u8,FIELD
    pub shared: Shared,
    pub within: Within,
    pub doubted: Doubted,
}

pub trait Parts {
    fn parts(&self);
}

#[automatically_derived]
impl Parts for Asked {
    fn parts(&self) {
        serde::write(&self.within);
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Within {
    pub had: u8,FIELD
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Doubted {
    pub had: u8,FIELD
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Ungiven {
    pub doubted: Doubted,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Shared {
    pub had: u8,FIELD
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Filed {
    pub shared: Option<Shared>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Sent {
    pub had: u8,FIELD
}

pub struct Sends;

impl Route for Sends {
    type Ask = Sent;
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Index {
    pub had: u8,FIELD
    pub held: Held,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Held {
    pub had: u8,FIELD
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Ended {
    pub had: u8,FIELD
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Stays {
    pub had: u8,FIELD
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Late {
    pub had: u8,FIELD
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Undigested {
    pub had: u8,FIELD
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Unsaved {
    pub had: u8,FIELD
}

pub const FORM: u32 = NUMBER;
pub const SAME: u32 = 1;
pub const NEW: u32 = NUMBER;
pub const MADE: &str = env!(\"SHOP_CODE\");

pub struct Files;

impl Files {
    pub const ENDING: &'static str = \".shop-NUMBER.gz\";
}

pub fn saves(filed: &Filed, sent: &[Sent], ended: &Ended, late: &Late) {
    serde::write(filed);
    serde::write(&sent.first());
    serde::write(ended);
    serde::write(late);
}

pub fn keeps(index: Index, stays: Stays, made: Undigested, digested: digested::Digested) {
    serde::write(&index);
    serde::write(&stays);
    serde::write(&made);
    serde::write(&digested);
}
";

const DIGESTED: &str = "
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Digested {
    pub had: u8,FIELD
}
";

const DIGESTS: &str = "fn main() {
    println!(\"cargo::rerun-if-changed=src/digested.rs\");
    let text = std::fs::read_to_string(\"src/digested.rs\").unwrap();
    println!(\"cargo::rustc-env=SHOP_CODE={}\", text.len());
}
";

const MARKS: &str = "[[socket]]
trait = \"shop::Route\"

[[named]]
type = \"shop::Index\"
by = \"shop::FORM\"

[[named]]
type = \"shop::Ended\"
by = \"shop::Files::ENDING\"

[[named]]
type = \"shop::Stays\"
by = \"shop::SAME\"

[[named]]
type = \"shop::Undigested\"
by = \"shop::MADE\"

[[named]]
type = \"shop::digested::Digested\"
by = \"shop::MADE\"
";

const LATE: &str = "
[[named]]
type = \"shop::Late\"
by = \"shop::NEW\"
";

impl Program {
    /// A package `shop` with these `files`, beside the sample serde.
    fn storing(files: &[(&str, &str)]) -> Outcome<Program> {
        let package = |name: &str, more: &str| MANIFEST.replace("NAME", name) + more;
        let serde = format!(
            "{SERDE}pub fn write<T: Serialize>(_: &T) {{}}\nimpl<T: Serialize> Serialize for Option<T> {{}}\nimpl<T: Serialize> Serialize for Vec<T> {{}}\nimpl<T: Deserialize> Deserialize for Vec<T> {{}}\nimpl<T: Serialize> Serialize for &T {{}}\npub use serde_core::de;\n"
        );
        let own = [
            (
                "Cargo.toml",
                package(
                    "shop",
                    "[dependencies]\nserde = { path = \"serde\" }\n[workspace]\nexclude = [\"serde\", \"serde_core\", \"serde_derive\"]\n",
                ),
            ),
            (
                "serde/Cargo.toml",
                package(
                    "serde",
                    "[dependencies]\nserde_core = { path = \"../serde_core\" }\nserde_derive = { path = \"../serde_derive\" }\n",
                ),
            ),
            ("serde/src/lib.rs", serde),
            ("serde_core/Cargo.toml", package("serde_core", "")),
            (
                "serde_core/src/lib.rs",
                "pub mod de { pub mod ignored_any { pub struct IgnoredAny; } }\n"
                    .to_owned(),
            ),
            (
                "serde_derive/Cargo.toml",
                package("serde_derive", "[lib]\nproc-macro = true\n"),
            ),
            ("serde_derive/src/lib.rs", SERDE_DERIVE.to_owned()),
        ];
        let own = own.iter().map(|(file, text)| (*file, text.as_str()));
        let all: Vec<(&str, &str)> = own.chain(files.iter().copied()).collect();
        Program::of(&all)
    }
}

/// An index of a program whose types changed.
trait Changed {
    /// What it brings about stored data since `before`.
    fn changed(&self, before: &Index) -> Outcome<Vec<Find>>;
}

impl Changed for Index {
    fn changed(&self, before: &Index) -> Outcome<Vec<Find>> {
        let touched = BTreeSet::from([TYPES, "src/digested.rs"]);
        let finds = self.brings(before, &touched).ok_or("no lints")?;
        let ours =
            |find: &Find| [SHOWN, STORED, UNPROVABLE].contains(&find.lint.as_str());
        Ok(finds.into_iter().filter(ours).collect())
    }
}

/// The types that the shop is asked about once each of them needs one more field.
static ASKED: LazyLock<Vec<String>> = LazyLock::new(|| asked().expect("both compile"));

fn asked() -> Outcome<Vec<String>> {
    let form = |text: &str, field: &str, number: &str| {
        text.replace("FIELD", field).replace("NUMBER", number)
    };
    let program = Program::storing(&[
        (TYPES, &form(SHOP, "", "1")),
        ("src/digested.rs", &form(DIGESTED, "", "1")),
        ("build.rs", DIGESTS),
        ("stored.toml", MARKS),
    ])?;
    let before = program.indexed()?;
    let more = "\n    pub more: u8,";
    program.write(TYPES, &form(SHOP, more, "2"))?;
    program.write("src/digested.rs", &form(DIGESTED, more, "2"))?;
    program.write("stored.toml", &format!("{MARKS}{LATE}"))?;
    let after = program.indexed()?;
    let finds = after.changed(&before)?;
    let of = |find: Find| find.key.split("::").next().map(str::to_owned);
    Ok(finds.into_iter().filter_map(of).collect())
}

/// A type of the shop by its name.
trait Asks {
    fn is_asked(&self) -> bool;
}

impl Asks for str {
    fn is_asked(&self) -> bool {
        ASKED.iter().any(|of| of == self)
    }
}

/// Breaks: ask about a type that only a route holds, itself or by another one; or take what a derive writes for the code's own.
#[test]
fn what_goes_over_a_socket_alone_is_not_asked_about() {
    assert!(!"Asked".is_asked(), "{:?}", *ASKED);
    assert!(!"Within".is_asked(), "{:?}", *ASKED);
}

/// Breaks: pass over a type that a route holds and a file too, by a type that is stored; one that the code gives to serde
/// itself; or one that nothing is known to store, or that lies in such a one.
#[test]
fn what_a_route_and_a_file_share_is_asked_about() {
    assert!("Shared".is_asked(), "{:?}", *ASKED);
    assert!("Sent".is_asked(), "{:?}", *ASKED);
    assert!("Unsaved".is_asked(), "{:?}", *ASKED);
    assert!("Doubted".is_asked(), "{:?}", *ASKED);
}

/// Break: ask about what stands in a file whose name another number changes, or what only that holds.
#[test]
fn what_a_file_of_another_name_holds_is_not_asked_about() {
    assert!(!"Index".is_asked(), "{:?}", *ASKED);
    assert!(!"Held".is_asked(), "{:?}", *ASKED);
    assert!(!"Ended".is_asked(), "{:?}", *ASKED);
}

/// Break: take the mark itself for a change of the name.
#[test]
fn a_number_that_stays_is_asked_about() {
    assert!("Stays".is_asked(), "{:?}", *ASKED);
}

/// Break: take a mark that comes with the change, and an author writes the question away.
#[test]
fn a_mark_that_comes_with_the_change_does_not_count() {
    assert!("Late".is_asked(), "{:?}", *ASKED);
}

/// Break: take a digest for one of every file.
#[test]
fn a_digest_counts_for_what_its_build_script_reads() {
    assert!(!"Digested".is_asked(), "{:?}", *ASKED);
    assert!("Undigested".is_asked(), "{:?}", *ASKED);
}

/// Types of which each changes in its own way, before and after.
const OLD: &str = "
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Take { pub dev: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Both { pub dev: u8, pub disk: Option<u8> }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Second { pub dev: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Beside { pub dev: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Neither { pub dev: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Unread { pub dev: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Ignored { pub dev: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Newer { pub dev: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Emptied { pub dev: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Strange { pub dev: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Whole { pub dev: u8, pub disk: Option<u8> }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Turned { pub old: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Untold { pub old: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub enum Kinds { Bare, Old { had: u8 }, Gone(u8) }

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(tag = \"kind\")]
pub enum Tagged { One { had: u8 }, Two { had: u8 } }

#[derive(serde::Serialize, serde::Deserialize)]
pub enum Retold { One { had: u8 } }

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum Loose { One { had: u8 } }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Flat { #[serde(flatten)] pub part: Part }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Part { pub part: u8 }
";

const NEWER: &str = "
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Take { pub dev: u8, pub disk: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Both { pub dev: u8, pub disk: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Second { pub dev: u8, pub disk: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Beside { pub dev: u8, pub disk: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Neither { pub dev: u8, pub disk: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Unread { pub dev: u8, pub disk: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Ignored { pub dev: u8, pub disk: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Newer { pub dev: u8, pub disk: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Emptied { pub dev: u8, pub disk: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Strange { pub dev: u8, pub disk: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Whole { pub dev: u8, pub disk: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Turned { pub new: Option<u8> }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Untold { pub new: Option<u8> }

#[derive(serde::Serialize, serde::Deserialize)]
pub enum Kinds { Bare }

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(tag = \"kind\")]
pub enum Tagged { One { had: u8, more: u8 }, Two { had: u8, more: u8 } }

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(tag = \"kind\")]
pub enum Retold { One { had: u8 } }

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum Loose { One { had: u8, more: u8 } }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Flat { #[serde(flatten)] pub part: Part, pub more: u8 }

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Part { pub part: u8 }
";

/// The texts of the version before, each by its type.
const TEXTS: [(&str, &str); 21] = [
    ("tests/stored/shop.Both.json", "{\"dev\": 1}\n"),
    (
        "tests/stored/shop.Both.jsonl",
        "{\"dev\": 1, \"disk\": 2}\n",
    ),
    (
        "tests/stored/shop.Second.json",
        "{\"dev\": 1, \"disk\": 2}\n",
    ),
    ("tests/stored/shop.Second.jsonl", "{\"dev\": 1}\n"),
    ("tests/stored/shop.Beside.json", "{\"dev\": 1}\n"),
    ("tests/stored/shop.Beside.jsonl", "{\"dev\": 1}\n"),
    (
        "tests/stored/shop.Neither.json",
        "{\"dev\": 1, \"disk\": 2}\n",
    ),
    (
        "tests/stored/shop.Neither.jsonl",
        "{\"dev\": 1, \"disk\": 2}\n",
    ),
    ("tests/stored/shop.Take.json", "{\"dev\": 1}\n"),
    ("tests/stored/shop.Unread.json", "{\"dev\": 1}\n"),
    ("tests/stored/shop.Ignored.json", "{\"dev\": 1}\n"),
    (
        "tests/stored/shop.Newer.json",
        "{\"dev\": 1, \"disk\": 2}\n",
    ),
    ("tests/stored/shop.Emptied.json", "{}\n"),
    (
        "tests/stored/shop.Strange.json",
        "{\"dev\": 1, \"odd\": 2}\n",
    ),
    (
        "tests/stored/shop.Whole.json",
        "{\"dev\": 1, \"disk\": 2}\n",
    ),
    ("tests/stored/shop.Turned.json", "{\"old\": 1}\n"),
    (
        "tests/stored/shop.Kinds.jsonl",
        "\"Bare\"\n{\"Old\": {\"had\": 1}}\n",
    ),
    (
        "tests/stored/shop.Tagged.json",
        "{\"kind\": \"One\", \"had\": 1}\n",
    ),
    ("tests/stored/shop.Retold.json", "{\"One\": {\"had\": 1}}\n"),
    ("tests/stored/shop.Loose.json", "{\"had\": 1}\n"),
    ("tests/stored/shop.Flat.json", "{\"part\": 1}\n"),
];

const READS: &str = "
#[test]
fn an_older_one_reads() {
    let texts = [
        include_str!(\"stored/shop.Take.json\"),
        include_str!(\"stored/shop.Both.json\"),
        include_str!(\"stored/shop.Both.jsonl\"),
        include_str!(\"stored/shop.Second.jsonl\"),
        include_str!(\"stored/shop.Beside.jsonl\"),
        include_str!(\"stored/shop.Newer.json\"),
        include_str!(\"stored/shop.Emptied.json\"),
        include_str!(\"stored/shop.Strange.json\"),
        include_str!(\"stored/shop.Whole.json\"),
        include_str!(\"stored/shop.Turned.json\"),
        include_str!(\"stored/shop.Kinds.jsonl\"),
        include_str!(\"stored/shop.Tagged.json\"),
        include_str!(\"stored/shop.Retold.json\"),
        include_str!(\"stored/shop.Loose.json\"),
        include_str!(\"stored/shop.Flat.json\"),
    ];
    assert_eq!(texts.len(), 15);
}

#[test]
fn the_same_one_reads_again() {
    assert_ne!(include_str!(\"stored/shop.Take.json\"), \"\");
}

#[test]
#[ignore]
fn an_ignored_one_reads() {
    assert_eq!(include_str!(\"stored/shop.Ignored.json\"), \"\");
}
";

/// What a change of those types brings: each find by its lint and its words.
static SHOWS: LazyLock<Vec<(String, String)>> =
    LazyLock::new(|| shows().expect("both compile"));

fn shows() -> Outcome<Vec<(String, String)>> {
    let program = Program::storing(&[(TYPES, OLD)])?;
    let before = program.indexed()?;
    program.write(TYPES, NEWER)?;
    program.write("tests/old.rs", READS)?;
    for (file, text) in TEXTS {
        program.write(file, text)?;
    }
    let finds = program.indexed()?.changed(&before)?;
    Ok(finds
        .into_iter()
        .map(|find| (find.lint, find.says))
        .collect())
}

/// What the lint asks about the type `of`, and what it says that a test shows of it.
fn told(of: &str) -> [Vec<&'static str>; 2] {
    [STORED, SHOWN].map(|lint| told_by(lint, of))
}

/// What `lint` says of the type `of`.
fn told_by(lint: &str, of: &str) -> Vec<&'static str> {
    let begins = format!("`{of}` ");
    let own = SHOWS.iter().filter(|(by, _)| by == lint);
    let says = own.map(|(_, says)| says.as_str());
    says.filter(|says| says.starts_with(&begins)).collect()
}

/// Breaks: ask about it all the same; say nothing of it; or name the last of the tests that read its text.
#[test]
fn a_change_that_a_test_shows_is_told_and_not_asked_about() {
    let shown = "`Take` needs `disk`, which a stored one may lack: shown by `old::an_older_one_reads`";
    assert_eq!(told("Take"), [vec![], vec![shown]]);
}

/// Breaks: keep the first text of a type alone, or the last; or look for a test of the first alone that shows the change.
#[test]
fn each_text_of_a_type_counts() {
    for of in ["Both", "Second", "Beside"] {
        let shown = format!(
            "`{of}` needs `disk`, which a stored one may lack: shown by `old::an_older_one_reads`"
        );
        assert_eq!(told(of), [vec![], vec![shown.as_str()]]);
    }
}

/// Break: name one text of several that do not show the change, and say nothing of the others.
#[test]
fn the_texts_that_do_not_show_the_change_are_counted() {
    let [asked, shown] = told("Neither");
    let why = "(`tests/stored/shop.Neither.json` and 1 more hold none of the version before without `disk`)";
    assert!(asked[0].ends_with(why), "{asked:?}");
    assert_eq!(shown, Vec::<&str>::new());
}

/// Breaks: take a text that no test names, or that an ignored one names, for a proof.
#[test]
fn a_text_that_no_running_test_names_shows_nothing() {
    for of in ["Unread", "Ignored"] {
        let asked = format!(
            "`{of}` needs `disk`, which a stored one may lack: give `disk` `#[serde(default)]`, or let a test read \
             `tests/stored/shop.{of}.json` by the program's own reader and say what comes out (no test that runs names it)"
        );
        assert_eq!(told(of), [vec![asked.as_str()], vec![]]);
    }
}

/// Breaks: take a text of the new form for one of the old, or one that lacks a field which the old form needs or has one that it
/// does not know; or one of the old form that has the field.
#[test]
fn a_text_that_does_not_show_the_change_is_named() {
    for of in ["Newer", "Whole", "Emptied", "Strange"] {
        let [asked, shown] = told(of);
        let why = format!(
            "(`tests/stored/shop.{of}.json` holds none of the version before without `disk`)"
        );
        assert!(asked[0].ends_with(&why), "{asked:?}");
        let beside = format!("as one more line of `tests/stored/shop.{of}.jsonl`, leave");
        assert!(asked[0].contains(&beside), "{asked:?}");
        assert_eq!(shown, Vec::<&str>::new());
    }
}

/// Breaks: read as many texts as code; or mark nothing, without a word, where the marks do not read.
#[test]
fn what_a_program_says_of_its_stored_data_is_refused_by_its_name() -> Outcome {
    let program = Program::storing(&[(TYPES, OLD)])?;
    let much = "\n".repeat((1 << 20) + 1);
    for (file, text, kept, says) in [
        (
            "tests/stored/shop.Take.jsonl",
            much.as_str(),
            "{}",
            "the texts below `tests/stored/` take more than 1 MB",
        ),
        (
            "stored.toml",
            "[[plug]]",
            "",
            "`stored.toml` does not read: ",
        ),
    ] {
        program.write(file, text)?;
        let made = program.compile(&program.path().commit_all("a fault"))?;
        let told = String::from_utf8(made.stderr)?;
        assert!(!made.status.success() && told.contains(says), "{told}");
        program.write(file, kept)?;
    }
    program.indexed().map(drop)
}

/// Its value would be lost without a word. Break: ask nothing where the new field may be missing.
#[test]
fn a_required_field_renamed_to_an_optional_one_is_asked_about() {
    let [asked, shown] = told("Untold");
    let begins = "`Untold` reads what stood as `old` no more: give what took the place of `old` a `#[serde(alias)]`, or lay";
    assert!(asked[0].starts_with(begins), "{asked:?}");
    assert_eq!(shown, Vec::<&str>::new());
    let shown =
        "`Turned` reads what stood as `old` no more: shown by `old::an_older_one_reads`";
    assert_eq!(told("Turned"), [vec![], vec![shown]]);
}

/// Break: take a text of one kind for one of another, by whatever way the kinds are told.
#[test]
fn a_text_shows_what_it_holds_of_its_own_kind_alone() {
    let [asked, shown] = told("Kinds");
    assert!(
        asked[0].starts_with("`Kinds` reads the kind `Gone` no more: "),
        "{asked:?}"
    );
    let old = "`Kinds` reads the kind `Old` no more: shown by `old::an_older_one_reads`";
    assert_eq!(shown, [old]);
    let [asked, shown] = told("Tagged");
    assert!(
        asked[0].starts_with("`Tagged` needs `Two.more`, "),
        "{asked:?}"
    );
    assert!(
        shown[0].starts_with("`Tagged` needs `One.more`, "),
        "{shown:?}"
    );
    let [asked, shown] = told("Retold");
    assert_eq!(asked, Vec::<&str>::new());
    assert!(shown[0].starts_with("`Retold` tells its kinds apart in another way: "));
}

/// Breaks: take any text for one of a type that nobody can hold it against; or ask by the lint that a test ends, which may
/// refuse the change for good.
#[test]
fn a_type_that_no_text_tells_is_asked_about_by_a_lint_of_its_own() {
    for (of, why) in [
        ("Loose", "its kinds are told apart without their names"),
        ("Flat", "the fields of another type stand among its own"),
    ] {
        assert_eq!(told(of), [vec![], vec![]] as [Vec<&str>; 2]);
        let asked = told_by(UNPROVABLE, of);
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert!(asked[0].ends_with(why), "{asked:?}");
    }
}
