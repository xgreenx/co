//! The tests that a change picks. Each test compiles a small workspace before and after its change.

use co_callers::{
    Affected,
    Asked,
    Picked,
    Shelf,
};
use co_core::System;
use co_fixtures::github::Repo as _;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
};

use crate::compiled::{
    Outcome,
    Program,
};

const KIT: &str = "pub mod far;
pub mod near;

use near::Step;
use std::cmp::max as chosen;

pub trait Store {
    fn put(&self) -> u8;

    fn twice(&self) -> u8 {
        self.put() * 2
    }
}

pub struct Disk;

impl Store for Disk {
    fn put(&self) -> u8 {
        1
    }
}

pub struct Fake;

impl Store for Fake {
    fn put(&self) -> u8 {
        2
    }
}

impl<T> Store for Vec<T> {
    fn put(&self) -> u8 {
        3
    }
}

pub fn writes(store: &dyn Store) -> u8 {
    store.put()
}

pub const MOST: u8 = 4;

pub const TOLD: &str = include_str!(\"told.txt\");

pub static TABLE: [u8; 1] = [5];

pub struct Size {
    pub wide: u8,
}

#[macro_export]
macro_rules! six {
    () => {
        6
    };
}

pub struct Lock;

impl Drop for Lock {
    fn drop(&mut self) {
        drop(7);
    }
}

pub struct Never;

pub struct Turned;

impl From<Never> for Turned {
    fn from(_: Never) -> Turned {
        drop(14);
        Turned
    }
}

pub fn makes() -> Turned {
    Turned
}

fn fails() -> Result<(), Never> {
    panic!()
}

pub fn turns() -> Result<(), Turned> {
    fails()?;
    Ok(())
}

impl From<u8> for near::Step {
    fn from(_: u8) -> near::Step {
        drop(13);
        near::Step
    }
}

pub fn steps() -> u8 {
    Step.go()
}

pub fn chooses() -> u8 {
    chosen(8, 9)
}

pub fn alone() -> u8 {
    10
}

pub const NOTE: &str = \"
// one
  two
\";

macro_rules! told {
    ($(#[doc = $text:literal])* $name:ident) => {
        pub const $name: &str = concat!($($text),*);
    };
}

told! {
    /// Helps.
    HELP
}

/// A page.
#[derive(Debug)]
pub struct Paper {
    /// Its size.
    pub size: u8,
}
";

const KIT_TESTS: &str = "use kit::*;

#[test]
fn a_fake_is_written() {
    assert!(writes(&Fake) > 0);
}

#[test]
fn a_disk_is_written() {
    assert!(writes(&Disk) > 0);
}

#[test]
fn a_constant_is_read() {
    assert!(MOST > 0);
}

#[test]
fn a_text_is_taken_in() {
    assert!(!TOLD.is_empty());
}

#[test]
fn a_file_is_taken_in() {
    assert!(!include_str!(\"both.txt\").is_empty());
}

#[test]
fn the_same_file_is_read() {
    assert!(std::fs::read(\"tests/both.txt\").is_ok());
}

#[test]
fn a_static_is_read() {
    assert!(TABLE[0] > 0);
}

#[test]
fn a_type_is_made() {
    assert!(Size { wide: 1 }.wide > 0);
}

#[test]
fn a_macro_is_called() {
    assert!(six!() > 0);
}

#[test]
fn a_lock_is_held() {
    let _lock = Lock;
}

#[test]
fn a_step_is_gone() {
    assert!(steps() > 0);
}

#[test]
fn one_is_chosen() {
    assert!(chooses() > 0);
}

#[test]
fn an_error_is_turned() {
    assert!(turns().is_err());
}

#[test]
fn one_is_made() {
    drop(makes());
}

#[test]
fn a_note_is_read() {
    assert!(!NOTE.is_empty());
}

#[test]
fn a_help_is_read() {
    assert!(!HELP.is_empty());
}

#[test]
fn a_paper_is_made() {
    assert!(Paper { size: 1 }.size > 0);
}

#[test]
fn it_stands_alone() {
    helped();
}

fn helped() {
    assert!(alone() > 0);
}
";

const SHOP_TESTS: &str = "#[test]
fn the_program_runs() {
    let made = std::process::Command::new(env!(\"CARGO_BIN_EXE_shop\")).status();
    assert!(made.is_ok());
}

#[test]
fn nothing_is_started() {
    assert_ne!(\"..\", \".\");
}

#[test]
fn a_text_of_the_yard_is_read() {
    assert!(!include_str!(\"../../yard/one.txt\").is_empty());
}

#[test]
fn a_folder_of_the_yard_is_read() {
    let texts = concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../yard/texts\");
    assert!(std::fs::read_dir(texts).is_ok());
}
";

const FILES: [(&str, &str); 25] = [
    (
        "Cargo.toml",
        "[workspace]\nmembers = [\"kit\", \"shop\", \"yard\"]\nresolver = \"3\"\n",
    ),
    (
        "kit/Cargo.toml",
        "[package]\nname = \"kit\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ndeep = \"1.0.0\"\n",
    ),
    ("kit/src/lib.rs", KIT),
    (
        "kit/src/near.rs",
        "pub struct Step;\n\nimpl Step {\n    pub fn go(&self) -> u8 {\n        11\n    }\n}\n",
    ),
    (
        "kit/src/far.rs",
        "pub struct Step;\n\nimpl Step {\n    pub fn go(&self) -> u8 {\n        12\n    }\n}\n",
    ),
    ("kit/tests/kit.rs", KIT_TESTS),
    (
        "shop/Cargo.toml",
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nkit = { path = \"../kit\" }\nloud = \"1.0.0\"\n",
    ),
    (
        "shop/src/main.rs",
        "fn main() {\n    drop(kit::alone());\n}\n",
    ),
    ("shop/tests/shop.rs", SHOP_TESTS),
    (
        "yard/Cargo.toml",
        "[package]\nname = \"yard\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nloud = \"1.0.0\"\n",
    ),
    (
        ".cargo/config.toml",
        "[source.crates-io]\nreplace-with = \"near\"\n[source.near]\ndirectory = \"vendor\"\n",
    ),
    (
        "vendor/loud/Cargo.toml",
        "[package]\nname = \"loud\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[features]\ntall = [\"deep/low\"]\n[dependencies]\ndeep = \"1.0.0\"\n",
    ),
    (
        "vendor/deep/Cargo.toml",
        "[package]\nname = \"deep\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[features]\nlow = []\n",
    ),
    ("vendor/deep/src/lib.rs", ""),
    ("vendor/deep/.cargo-checksum.json", "{\"files\":{}}"),
    ("vendor/loud/src/lib.rs", ""),
    ("vendor/loud/.cargo-checksum.json", "{\"files\":{}}"),
    (
        "kit/build.rs",
        "fn main() {\n    drop(std::fs::read(\"../made/three.txt\"));\n}\n",
    ),
    ("made/three.txt", "three\n"),
    ("kit/tests/both.txt", "both\n"),
    ("yard/src/lib.rs", "pub fn stands() {}\n"),
    ("yard/one.txt", "one\n"),
    ("kit/src/told.txt", "told\n"),
    ("yard/texts/two.txt", "two\n"),
    ("README.md", "A kit and a shop.\n"),
];

/// Two packages that use a third, which comes from git.
const FROM_GIT: [(&str, &str); 10] = [
    (
        "Cargo.toml",
        "[workspace]\nmembers = [\"kit\", \"yard\"]\nresolver = \"3\"\n",
    ),
    (
        "Cargo.lock",
        "version = 4\n\n[[package]]\nname = \"kit\"\nversion = \"0.1.0\"\ndependencies = [\"wide\"]\n\n[[package]]\nname = \"wide\"\nversion = \"1.0.0\"\nsource = \"git+https://example.invalid/wide?rev=1111111111111111111111111111111111111111#1111111111111111111111111111111111111111\"\n\n[[package]]\nname = \"yard\"\nversion = \"0.1.0\"\ndependencies = [\"wide\"]\n",
    ),
    (
        "kit/Cargo.toml",
        "[package]\nname = \"kit\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nwide = { git = \"https://example.invalid/wide\", rev = \"1111111111111111111111111111111111111111\" }\n",
    ),
    ("kit/src/lib.rs", "#[test]\nfn it_stands() {}\n"),
    (
        "yard/Cargo.toml",
        "[package]\nname = \"yard\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nwide = { git = \"https://example.invalid/wide\", rev = \"1111111111111111111111111111111111111111\" }\n",
    ),
    ("yard/src/lib.rs", ""),
    (
        ".cargo/config.toml",
        "[source.\"git+https://example.invalid/wide\"]\ngit = \"https://example.invalid/wide\"\nrev = \"1111111111111111111111111111111111111111\"\nreplace-with = \"near\"\n[source.near]\ndirectory = \"vendor\"\n",
    ),
    (
        "vendor/wide/Cargo.toml",
        "[package]\nname = \"wide\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[features]\nlow = []\n",
    ),
    ("vendor/wide/src/lib.rs", ""),
    ("vendor/wide/.cargo-checksum.json", "{\"files\":{}}"),
];

/// In a file, the text that becomes another one; a file that is not there begins with that.
struct Change<'t>(&'t str, &'t str, &'t str);

impl Change<'_> {
    /// What it picks.
    fn affected(&self) -> Outcome<Affected> {
        self.affected_in(&FILES)
    }

    /// What it picks in the workspace of `files`.
    fn affected_in(&self, files: &[(&str, &str)]) -> Outcome<Affected> {
        let Change(file, old, new) = *self;
        let program = Program::of(files)?;
        let before = program.indexed()?;
        let text = match old {
            "" => new.to_owned(),
            old => {
                let text = fs::read_to_string(program.path().join(file))?;
                assert_eq!(text.matches(old).count(), 1, "{old:?} stands there once");
                text.replace(old, new)
            }
        };
        program.write(file, &text)?;
        let head = program.path().commit_all("a change").parse()?;
        let state = tempfile::tempdir()?;
        let shelf = Shelf::of(state.path(), &"a/shop".parse()?);
        shelf.keep(&before, None)?;
        shelf.keep(&program.index_of(&head)?, Some(before.commit()))?;
        let asked = Asked {
            clone: program.path(),
            base: before.commit().clone(),
            head,
        };
        Ok(shelf
            .affected(&asked, &System::default())?
            .ok_or("no list")?)
    }

    /// The names of the tests that are picked one by one.
    fn picked(&self) -> Outcome<Vec<String>> {
        let affected = self.affected()?;
        assert_eq!(affected.all, 22);
        match affected.picked {
            Picked::Some { tests, whole } if whole.is_empty() => {
                Ok(tests.into_iter().map(|test| test.name).collect())
            }
            other => Err(format!("not one by one: {other:?}").into()),
        }
    }
}

const KIT_LIB: &str = "kit/src/lib.rs";

/// Break: count a call by a trait for each type that has it.
#[test]
fn an_implementation_is_run_where_the_test_reaches_its_type() -> Outcome {
    let of_disk = "1\n    }\n}\n\npub struct Fake";
    let changed = of_disk.replacen('1', "21", 1);
    assert_eq!(
        Change(KIT_LIB, of_disk, &changed).picked()?,
        ["a_disk_is_written"]
    );
    Ok(())
}

/// Breaks: count another repository's trait where the test never reaches the other type of its head; or leave it out where
/// a `?` calls it without a name.
#[test]
fn an_implementation_is_run_where_the_test_reaches_every_type_in_its_head() -> Outcome {
    let found = Change(KIT_LIB, "drop(14)", "drop(34)").picked()?;
    assert_eq!(found, ["an_error_is_turned"]);
    Ok(())
}

/// Break: leave out an implementation whose type has no name.
#[test]
fn an_implementation_for_every_type_is_run_by_each_call_of_the_trait() -> Outcome {
    let found = Change(KIT_LIB, "        3\n", "        23\n").picked()?;
    assert_eq!(found, ["a_disk_is_written", "a_fake_is_written"]);
    Ok(())
}

/// Breaks: read functions alone; or take a test's helper for a test.
#[test]
fn whatever_a_test_names_is_run_by_it() -> Outcome {
    for (old, new, test) in [
        ("MOST: u8 = 4", "MOST: u8 = 24", "a_constant_is_read"),
        ("[5]", "[25]", "a_static_is_read"),
        ("pub wide", "#[doc(hidden)]\n    pub wide", "a_type_is_made"),
        ("        6\n", "        26\n", "a_macro_is_called"),
        ("drop(7)", "drop(27)", "a_lock_is_held"),
        ("drop(13)", "drop(33)", "a_step_is_gone"),
    ] {
        assert_eq!(Change(KIT_LIB, old, new).picked()?, [test], "{old}");
    }
    Ok(())
}

/// Break: look at the function's own text alone.
#[test]
fn a_name_that_means_another_item_changes_the_function_that_writes_it() -> Outcome {
    let of_ours = Change(KIT_LIB, "use near::Step", "use far::Step").picked()?;
    assert_eq!(of_ours, ["a_step_is_gone"]);
    let of_none = Change(
        KIT_LIB,
        "use near::Step;",
        "use near::Step;\npub use far::Step as Far;",
    )
    .picked()?;
    assert!(of_none.is_empty(), "{of_none:?}");
    let of_another = Change(KIT_LIB, "cmp::max as", "cmp::min as").picked()?;
    assert_eq!(of_another, ["one_is_chosen"]);
    Ok(())
}

/// Breaks: follow no program that a test starts; or take each test of a package for one that starts it.
#[test]
fn a_test_that_starts_a_program_runs_what_that_runs() -> Outcome {
    let found = Change(KIT_LIB, "    10\n", "    30\n").picked()?;
    assert_eq!(found, ["it_stands_alone", "the_program_runs"]);
    let program =
        Change("shop/src/main.rs", "    drop", "    let _ = 1;\n    drop").picked()?;
    assert_eq!(program, ["the_program_runs"]);
    Ok(())
}

/// Breaks: pick nothing for a change that no piece of code holds; or say nothing of why.
#[test]
fn what_the_index_places_nowhere_picks_its_package_and_those_that_use_it() -> Outcome {
    let of_kit =
        Change(KIT_LIB, "pub mod far", "#![allow(unused)]\npub mod far").affected()?;
    let Picked::Some { tests, whole } = &of_kit.picked else {
        return Err(format!("{of_kit:?}").into());
    };
    assert_eq!((tests.len(), whole.len()), (22, 1));
    assert!(whole.iter().all(|why| why.contains("#![allow(unused)]")));
    let of_shop = Change("shop/words.txt", "", "a word\n").affected()?;
    let Picked::Some { tests, whole } = &of_shop.picked else {
        return Err(format!("{of_shop:?}").into());
    };
    assert_eq!((tests.len(), whole.len()), (4, 1));
    assert!(tests.iter().all(|test| test.program == "shop::shop"));
    Ok(())
}

/// Breaks: pick less for a file that builds everything; or all for a text beside the packages.
#[test]
fn what_builds_everything_picks_every_test_and_a_text_none() -> Outcome {
    let built = Change(
        "Cargo.toml",
        "\"3\"\n",
        "\"3\"\n[profile.dev]\nopt-level = 1\n",
    )
    .affected()?;
    assert_eq!(built.all, 22);
    assert!(matches!(&built.picked, Picked::All(why) if why.contains("`Cargo.toml`")));
    let of_script = Change("scripts/run.sh", "", "true\n").affected()?;
    assert!(
        matches!(&of_script.picked, Picked::All(why) if why.contains("scripts/run.sh"))
    );
    let told = Change("README.md", "A kit", "One kit").affected()?;
    let depended = Change(
        "kit/Cargo.toml",
        "\"2024\"\n",
        "\"2024\"\ndescription = \"A kit\"\n",
    )
    .affected()?;
    assert!(matches!(&depended.picked, Picked::Some { whole, .. } if whole.len() == 1));
    let none = Picked::Some {
        tests: Vec::new(),
        whole: Vec::new(),
    };
    assert_eq!(told.picked, none);
    Ok(())
}

/// Breaks: hold a change against its own base alone; take a list that is not there for one without a change; or let go of
/// the lists that open requests need, a stranger's among them.
#[test]
fn a_shelf_holds_a_change_against_the_nearest_commit_that_has_a_list() -> Outcome {
    let program = Program::of(&FILES)?;
    let first = program.indexed()?;
    program.write("README.md", "Two kits and a shop.\n")?;
    let base = program.path().commit_all("the base").parse()?;
    program.write("shop/src/main.rs", "fn main() {}\n")?;
    let head = program.path().commit_all("a change").parse()?;
    let state = tempfile::tempdir()?;
    let shelf = Shelf::of(state.path(), &"a/shop".parse()?);
    let asked = Asked {
        clone: program.path(),
        base,
        head,
    };
    let affected = || shelf.affected(&asked, &System::default());
    assert_eq!(affected()?, None);
    shelf.keep(&program.index_of(&asked.head)?, Some(first.commit()))?;
    let alone = affected()?.ok_or("no list")?;
    assert!(
        matches!(&alone.picked, Picked::All(why) if why.contains("no commit before it"))
    );
    shelf.keep(&first, None)?;
    shelf.keep_only(&[asked.head.clone()].into(), &BTreeMap::new())?;
    let affected = affected()?.ok_or("no list")?;
    assert_eq!(affected.since, *first.commit());
    let Picked::Some { tests, .. } = &affected.picked else {
        return Err(format!("{affected:?}").into());
    };
    let names: Vec<&str> = tests.iter().map(|test| test.name.as_str()).collect();
    assert_eq!(names, ["the_program_runs"]);

    let theirs = shelf.stranger_s(7);
    theirs.keep(&program.index_of(&asked.head)?, Some(first.commit()))?;
    let open = [(7, asked.head.clone())].into();
    shelf.keep_only(&BTreeSet::new(), &open)?;
    let told = theirs.affected(&asked, &System::default())?;
    assert_eq!(
        told.ok_or("no list of a stranger's")?.since,
        *first.commit()
    );
    Ok(())
}

/// Breaks: look at the code of a test alone, and not at the files that it reads; take each `..` for a path; or pick
/// a package for a file that its code takes in as it is compiled.
#[test]
fn a_test_that_reads_files_by_a_path_is_picked_with_them() -> Outcome {
    for (file, test) in [
        ("yard/one.txt", "a_text_of_the_yard_is_read"),
        ("kit/src/told.txt", "a_text_is_taken_in"),
        ("yard/texts/two.txt", "a_folder_of_the_yard_is_read"),
    ] {
        let found = Change(file, "", "another\n").affected()?;
        let Picked::Some { tests, .. } = &found.picked else {
            return Err(format!("{found:?}").into());
        };
        let found: Vec<&str> = tests.iter().map(|test| test.name.as_str()).collect();
        assert_eq!(found, [test]);
    }
    Ok(())
}

/// Break: count a file that code takes in for that code alone, though another test reads it as it runs.
#[test]
fn a_file_taken_in_counts_for_each_test_that_reads_it_by_its_path() -> Outcome {
    let found = Change("kit/tests/both.txt", "both", "all").picked()?;
    assert_eq!(found, ["a_file_is_taken_in", "the_same_file_is_read"]);
    Ok(())
}

/// Breaks: count a feature for the package alone that asks for it; or as the manifests name it, and not as cargo builds it.
#[test]
fn a_feature_of_a_shared_dependency_picks_each_package_that_is_built_with_it() -> Outcome
{
    let found = Change(
        "yard/Cargo.toml",
        "loud = \"1.0.0\"",
        "loud = { version = \"1.0.0\", features = [\"tall\"] }",
    )
    .affected()?;
    let Picked::Some { tests, whole } = &found.picked else {
        return Err(format!("{found:?}").into());
    };
    // `tall` of the one turns on a feature of another, which `kit` uses.
    assert!(whole.iter().any(|why| why.contains("of kit")), "{whole:?}");
    assert_eq!((tests.len(), whole.len()), (22, 3), "{whole:?}");
    Ok(())
}

/// Break: take what cargo writes behind the address of a git repository for a part of its name.
#[test]
fn a_feature_of_a_dependency_from_git_picks_each_package_that_is_built_with_it() -> Outcome
{
    let found = Change(
        "yard/Cargo.toml",
        "wide = { git",
        "wide = { features = [\"low\"], git",
    )
    .affected_in(&FROM_GIT)?;
    let Picked::Some { tests, whole } = &found.picked else {
        return Err(format!("{found:?}").into());
    };
    assert!(whole.iter().any(|why| why.contains("of kit")), "{whole:?}");
    assert_eq!(tests.len(), 1);
    Ok(())
}

/// Break: take what a build script reads for a file that nobody does.
#[test]
fn what_a_build_script_reads_picks_every_test() -> Outcome {
    let found = Change("made/three.txt", "three", "four").affected()?;
    assert!(matches!(&found.picked, Picked::All(why) if why.contains("made/three.txt")));
    Ok(())
}

/// Breaks: leave out a line that looks like a comment, or its depth; or a comment that a macro or a derive reads.
#[test]
fn a_piece_counts_as_it_stands_with_the_comments_that_code_may_read() -> Outcome {
    for (old, new, test) in [
        ("// one", "// two", "a_note_is_read"),
        ("\n  two\n", "\n    two\n", "a_note_is_read"),
        ("/// Its size.", "/// Its width.", "a_paper_is_made"),
    ] {
        assert_eq!(Change(KIT_LIB, old, new).picked()?, [test], "{old}");
    }
    let of_a_macro = Change(KIT_LIB, "/// Helps.", "/// Helps more.").affected()?;
    let Picked::Some { tests, .. } = &of_a_macro.picked else {
        return Err(format!("{of_a_macro:?}").into());
    };
    let reads = tests.iter().any(|test| test.name == "a_help_is_read");
    assert!(reads, "{tests:?}");
    let of_a_function =
        Change(KIT_LIB, "pub fn alone", "/// Ten.\npub fn alone").picked()?;
    assert!(of_a_function.is_empty(), "{of_a_function:?}");
    Ok(())
}
