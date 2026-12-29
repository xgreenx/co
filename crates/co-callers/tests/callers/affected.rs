//! The tests that a change picks. Each test compiles a small workspace before and after its change.

use co_callers::{
    Affected,
    Asked,
    Index,
    NoList,
    Picked,
    RECORD,
    RanFunction,
    Record,
    Shelf,
    Test,
};
use co_core::{
    Sha,
    System,
};
use co_fixtures::github::Repo as _;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::PermissionsExt as _,
    path::Path,
};
use tempfile::TempDir;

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
        "fn main() {\n    println!(\"cargo::rerun-if-changed=../made/three.txt\");\n}\n",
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
pub(crate) struct Change<'t>(pub(crate) &'t str, pub(crate) &'t str, pub(crate) &'t str);

/// A workspace, and the shelf that holds the index of its commit.
pub(crate) struct Base {
    pub(crate) program: Program,
    commit: Sha,
    pub(crate) index: Index,
    shelf: Shelf,
    _state: TempDir,
}

impl Base {
    pub(crate) fn of(files: &[(&str, &str)]) -> Outcome<Base> {
        Base::of_program(Program::of(files)?)
    }

    fn of_program(program: Program) -> Outcome<Base> {
        let index = program.indexed()?;
        Base::on(program, index)
    }

    /// The same with the `index` of the last commit of `program`.
    pub(crate) fn on(program: Program, index: Index) -> Outcome<Base> {
        let state = tempfile::tempdir()?;
        let shelf = Shelf::of(state.path(), &"a/shop".parse()?);
        shelf.keep(&index, None)?;
        Ok(Base {
            program,
            commit: index.commit().clone(),
            index,
            shelf,
            _state: state,
        })
    }

    /// The same code with the manifests of `workspace`, so that nothing is compiled anew.
    fn with(&mut self, workspace: &Workspace<'_>) -> Outcome {
        for (file, text) in workspace.files() {
            self.program.write(&file, &text)?;
        }
        self.program.lock()?;
        self.commit = self.program.path().commit_all("other manifests").parse()?;
        self.lists(&self.commit)
    }

    /// Keeps the same index for `commit`, whose code has the same lines.
    fn lists(&self, commit: &Sha) -> Outcome {
        self.lists_as(commit, &[])
    }

    /// The same with other names in place of some.
    fn lists_as(&self, commit: &Sha, names: &[(&str, &str)]) -> Outcome {
        let index = serde_json::to_string(&self.index)?;
        let mut index = index.replace(self.index.commit().as_str(), commit.as_str());
        for (name, other) in names {
            index = index.replace(name, other);
        }
        Ok(self.shelf.keep(&Index::read(index.as_bytes())?, None)?)
    }

    /// Keeps a list for `commit` that has nothing of `kit`.
    fn lacks(&self, commit: &Sha) -> Outcome {
        let index = r#"{"commit":"COMMIT","items":[],"tests":{"commit":"COMMIT","files":[],"left_out":[],"lacks":["`kit` does not compile."],
            "scripts":{},"links":{"packages":{},"pieces":[]}}}"#;
        let index = index.replace("COMMIT", commit.as_str());
        Ok(self.shelf.keep(&Index::read(index.as_bytes())?, None)?)
    }

    /// What the files as they stand in `tree` pick.
    fn affected_by(&self, tree: &Sha) -> Outcome<Affected> {
        let (clone, runner) = (self.program.path(), System::default());
        let affected = self
            .shelf
            .picked(clone, (&self.commit, tree), tree, &runner)?;
        Ok(affected.ok_or("no list")?)
    }

    /// What `change` picks before anything compiled it. The files stay as they were.
    pub(crate) fn affected(&self, change: &Change<'_>) -> Outcome<Affected> {
        self.affected_by(&self.head(change, false)?)
    }

    /// What it picks once its commit has a list too.
    fn affected_compiled(&self, change: &Change<'_>) -> Outcome<Affected> {
        self.affected_by(&self.head(change, true)?)
    }

    /// The commit of `change`, with its list where it is `compiled`.
    fn head(&self, change: &Change<'_>, compiled: bool) -> Outcome<Sha> {
        let Change(file, old, new) = *change;
        let path = self.program.path().join(file);
        let was = fs::read_to_string(&path).ok();
        let text = match (old, &was) {
            ("", _) => new.to_owned(),
            (old, was) => {
                let was = was.as_deref().unwrap_or_default();
                assert_eq!(was.matches(old).count(), 1, "{old:?} stands there once");
                was.replace(old, new)
            }
        };
        self.program.write(file, &text)?;
        let clone = self.program.path();
        // The last one asked for may be the same.
        let head = match clone.run(&["status", "--porcelain"]).trim() {
            "" => clone.run(&["rev-parse", "HEAD"]).trim().parse()?,
            _ => clone.commit_all("a change").parse()?,
        };
        if compiled {
            self.shelf.keep(&self.program.index_of(&head)?, None)?;
        }
        match was {
            Some(was) => self.program.write(file, &was)?,
            None => fs::remove_file(path)?,
        }
        Ok(head)
    }

    /// Keeps a record by which each test of `kit` ran the functions that begin with a text of its commit, in `lib.rs` or, where
    /// that has none, in `near.rs`.
    fn record(&self, tests: &[(&str, &[&str])]) -> Outcome {
        self.record_of("kit::kit", tests)
    }

    /// The same of the tests of `program`.
    fn record_of(&self, program: &str, tests: &[(&str, &[&str])]) -> Outcome {
        let mut record = Record {
            version: RECORD,
            commit: self.commit.clone(),
            functions: Vec::new(),
            tests: BTreeMap::new(),
            skipped: BTreeSet::new(),
        };
        for (name, begins) in tests {
            let mut ran = BTreeSet::new();
            for begins in *begins {
                let found = [KIT_LIB, "kit/src/near.rs"].into_iter().find_map(|file| {
                    let text = fs::read_to_string(self.program.path().join(file)).ok()?;
                    let (above, _) = text.split_once(begins)?;
                    Some((file, above.lines().count() + begins.lines().count()))
                });
                let (file, first) = found.ok_or("no such function")?;
                let first = u32::try_from(first)?;
                ran.insert(u32::try_from(record.functions.len())?);
                record.functions.push(RanFunction {
                    file: file.to_owned(),
                    first,
                    last: first + 2,
                });
            }
            let test = Test {
                program: program.to_owned(),
                name: (*name).to_owned(),
            };
            record.tests.insert(test, ran);
        }
        Ok(self.shelf.keep_record(&record)?)
    }

    /// The names of the tests that `change` picks before anything compiled it, none for a whole package.
    pub(crate) fn picked(&self, change: &Change<'_>) -> Outcome<Vec<String>> {
        self.affected(change)?.picked.one_by_one()
    }

    /// The same once its commit has a list too.
    fn picked_compiled(&self, change: &Change<'_>) -> Outcome<Vec<String>> {
        self.affected_compiled(change)?.picked.one_by_one()
    }
}

/// The tests that are picked.
trait Names {
    /// Their names, where none is picked for a whole package.
    fn one_by_one(self) -> Outcome<Vec<String>>;

    /// Their names and why whole packages or programs are among them.
    fn with_whole(self) -> Outcome<(Vec<String>, Vec<String>)>;

    /// The change that asks for the list of its files.
    fn unlisted(self) -> Outcome<NoList>;
}

impl Names for Picked {
    fn one_by_one(self) -> Outcome<Vec<String>> {
        let (names, whole) = self.with_whole()?;
        match whole.is_empty() {
            true => Ok(names),
            false => Err(format!("not one by one: {names:?}, {whole:?}").into()),
        }
    }

    fn with_whole(self) -> Outcome<(Vec<String>, Vec<String>)> {
        match self {
            Picked::Some { tests, whole } => {
                Ok((tests.into_iter().map(|test| test.name).collect(), whole))
            }
            Picked::All(why) => Err(format!("all: {why}").into()),
            Picked::Unlisted(no_list) => Err(no_list.to_string().into()),
        }
    }

    fn unlisted(self) -> Outcome<NoList> {
        match self {
            Picked::Unlisted(no_list) => Ok(no_list),
            picked => Err(format!("{picked:?}").into()),
        }
    }
}

const KIT_LIB: &str = "kit/src/lib.rs";
const KIT_KIT: &str = "kit/tests/kit.rs";

/// Breaks: count a call by a trait for each type that has it; count another repository's trait where the test never reaches
/// the other type of its head, or leave it out where a `?` calls it without a name; or leave out an implementation whose
/// type has no name.
#[test]
fn an_implementation_is_run_where_the_test_reaches_every_type_in_its_head() -> Outcome {
    let base = Base::of(&FILES)?;
    let of_disk = "1\n    }\n}\n\npub struct Fake";
    let changed = of_disk.replacen('1', "21", 1);
    let of_disk = Change(KIT_LIB, of_disk, &changed);
    assert_eq!(base.picked(&of_disk)?, ["a_disk_is_written"]);
    let of_never = Change(KIT_LIB, "drop(14)", "drop(34)");
    assert_eq!(base.picked(&of_never)?, ["an_error_is_turned"]);
    let of_all = Change(KIT_LIB, "        3\n", "        23\n");
    let found = base.picked(&of_all)?;
    assert_eq!(found, ["a_disk_is_written", "a_fake_is_written"]);
    Ok(())
}

/// Breaks: read functions alone; or take a test's helper for a test.
#[test]
fn whatever_a_test_names_is_run_by_it() -> Outcome {
    let base = Base::of(&FILES)?;
    for (old, new, test) in [
        ("MOST: u8 = 4", "MOST: u8 = 24", "a_constant_is_read"),
        ("[5]", "[25]", "a_static_is_read"),
        ("pub wide", "#[doc(hidden)]\n    pub wide", "a_type_is_made"),
        ("        6\n", "        26\n", "a_macro_is_called"),
        ("drop(7)", "drop(27)", "a_lock_is_held"),
        ("drop(13)", "drop(33)", "a_step_is_gone"),
    ] {
        let found = base.affected_compiled(&Change(KIT_LIB, old, new))?;
        assert_eq!(found.known.len(), 22);
        let Picked::Some { tests, whole } = found.picked else {
            return Err(format!("{old}: all").into());
        };
        let names: Vec<&str> = tests.iter().map(|test| test.name.as_str()).collect();
        assert_eq!((names, whole.len()), (vec![test], 0), "{old}");
    }
    Ok(())
}

/// Breaks: look at the function's own text alone; leave out what another repository's name means; or pick anything by a change
/// that nothing tells yet, the whole of its crate too.
#[test]
fn a_name_that_means_another_item_changes_the_function_that_writes_it() -> Outcome {
    let base = Base::of(&FILES)?;
    let more = "use near::Step;\npub use far::Step as Far;";
    for (old, new, tests) in [
        ("use near::Step", "use far::Step", &["a_step_is_gone"][..]),
        ("use near::Step;", more, &[]),
        ("cmp::max as", "cmp::min as", &["one_is_chosen"]),
    ] {
        let change = Change(KIT_LIB, old, new);
        let what = base.affected(&change)?.picked.unlisted()?.what;
        assert!(what.contains(KIT_LIB), "{new}: {what}");
        assert_eq!(base.picked_compiled(&change)?, tests, "{new}");
    }
    Ok(())
}

/// Breaks: follow no program that a test starts; or take each test of a package for one that starts it.
#[test]
fn a_test_that_starts_a_program_runs_what_that_runs() -> Outcome {
    let base = Base::of(&FILES)?;
    let found = base.picked(&Change(KIT_LIB, "    10\n", "    30\n"))?;
    assert_eq!(found, ["it_stands_alone", "the_program_runs"]);
    let program = Change("shop/src/main.rs", "    drop", "    let _ = 1;\n    drop");
    assert_eq!(base.picked(&program)?, ["the_program_runs"]);
    Ok(())
}

/// The tests of a program that starts itself: `inner` holds those that a started one runs.
const AGAIN: &str = "use std::{env, process::Command};

const INNER: &str = \"inner::by_a_constant\";

fn runs(name: &str) -> bool {
    starts(Command::new(env::current_exe().unwrap()).args([\"--exact\", name, \"--ignored\"]))
}

fn starts(program: &mut Command) -> bool {
    program.arg(\"--nocapture\").status().is_ok()
}

mod inner {
    #[test]
    #[ignore]
    fn by_a_call() {
        assert!(kit::alone() > 0);
    }

    #[test]
    #[ignore]
    fn by_a_constant() {
        assert!(kit::chooses() > 0);
    }
}

#[test]
fn a_call_names_it() {
    assert!(runs(\"inner::by_a_call\"));
}

#[test]
fn a_constant_names_it() {
    assert!(runs(INNER));
}

#[test]
fn it_names_itself() {
    if env::var_os(\"AGAIN\").is_none() {
        assert!(runs(\"it_names_itself\"));
    }
}

#[test]
fn nothing_names_it() {
    assert!(runs(&[\"inner\", \"by_a_call\"].join(\"::\")));
}

#[test]
fn a_helper_of_another_crate_starts_it() {
    assert!(kit::far::starts(&[\"inner\", \"by_a_call\"].join(\"::\")));
}

#[test]
fn another_program_is_started() {
    assert!(Command::new(\"true\").status().is_ok());
}
";

/// What a library gives such tests.
const STARTS: &str = "
pub fn starts(name: &str) -> bool {
    let own = std::env::current_exe().unwrap();
    std::process::Command::new(own).args([\"--exact\", name]).status().is_ok()
}
";

/// The workspace with the program of [`AGAIN`].
fn starting_itself() -> Outcome<Base> {
    let far = "kit/src/far.rs";
    let was = FILES.iter().find(|(file, _)| *file == far);
    let text = format!("{}{STARTS}", was.ok_or("no such file")?.1);
    let mut files: Vec<(&str, &str)> =
        FILES.into_iter().filter(|(file, _)| *file != far).collect();
    files.extend([(far, text.as_str()), ("shop/tests/again.rs", AGAIN)]);
    Base::of(&files)
}

/// The tests of [`AGAIN`] that start their own program with a name that no text holds.
const UNNAMED: [&str; 2] = ["a_helper_of_another_crate_starts_it", "nothing_names_it"];

trait Unnamed {
    /// Which of [`UNNAMED`] are picked.
    fn unnamed(&self) -> Vec<&str>;
}

impl Unnamed for Affected {
    fn unnamed(&self) -> Vec<&str> {
        let Picked::Some { tests, .. } = &self.picked else {
            return Vec::new();
        };
        let names = tests.iter().map(|test| test.name.as_str());
        names.filter(|name| UNNAMED.contains(name)).collect()
    }
}

/// Breaks: follow no text to the test that it names; or follow that of a call alone, and not of a constant.
#[test]
fn a_test_that_starts_its_own_program_runs_the_test_that_it_names() -> Outcome {
    let base = starting_itself()?;
    let found = base.picked(&Change(KIT_LIB, "    10\n", "    30\n"))?;
    let by_a_call = [
        "it_stands_alone",
        "a_call_names_it",
        UNNAMED[0],
        "inner::by_a_call",
        UNNAMED[1],
        "the_program_runs",
    ];
    assert_eq!(found, by_a_call);
    let found = base.picked(&Change(KIT_LIB, "chosen(8, 9)", "chosen(18, 9)"))?;
    let by_a_constant = [
        "one_is_chosen",
        "a_constant_names_it",
        UNNAMED[0],
        "inner::by_a_constant",
        UNNAMED[1],
    ];
    assert_eq!(found, by_a_constant);
    Ok(())
}

/// Breaks: leave out a test that starts its own program with a name that no text holds, or that a helper of another crate
/// starts; or pick one that names itself, that starts another program, that a record tells of, of whose program no test
/// reaches the change, or that cargo does not run in the folder.
#[test]
fn a_test_that_starts_its_own_program_by_no_name_may_run_each_test_there() -> Outcome {
    let base = starting_itself()?;
    let alone = Change(KIT_LIB, "    10\n", "    30\n");
    let unnamed = UNNAMED;
    assert_eq!(base.affected(&alone)?.unnamed(), unnamed);
    assert_eq!(base.affected_compiled(&alone)?.unnamed(), unnamed);
    let mut kept = base.affected(&alone)?;
    kept.keep_to(Path::new(""));
    assert_eq!(kept.unnamed(), unnamed);
    kept.workspaces.insert("shop".to_owned(), "far".to_owned());
    kept.keep_to(Path::new(""));
    assert_eq!(kept.unnamed(), [""; 0], "in another workspace");
    let made = Change(KIT_LIB, "drop(7)", "drop(27)");
    assert_eq!(base.affected(&made)?.unnamed(), [""; 0]);

    base.record_of("shop::again", &[("nothing_names_it", &["pub fn chooses("])])?;
    assert_eq!(base.affected(&alone)?.unnamed(), unnamed[..1]);
    Ok(())
}

/// Breaks: leave them out where the list of a commit of the change tells the tests, for what that commit brought or for
/// what differs since.
#[test]
fn a_list_of_the_change_picks_the_tests_that_start_their_own_program() -> Outcome {
    let base = starting_itself()?;
    let clone = base.program.path();
    let laid = |text: &str| -> Outcome<Sha> {
        base.program.write(KIT_LIB, text)?;
        Ok(clone.commit_all("a change").parse()?)
    };
    let both = UNNAMED;
    let was = fs::read_to_string(clone.join(KIT_LIB))?;
    // Only a list tells what a new function affects.
    let more = "\npub fn more() {}\n";
    let [here, later] = [("drop(7)", "drop(27)"), ("    10\n", "    30\n")];
    for (first, last) in [(here, later), (later, here)] {
        let brought = was.replace(first.0, first.1) + more;
        let commit = laid(&brought)?;
        base.shelf.keep(&base.program.index_of(&commit)?, None)?;
        let since = laid(&brought.replace(last.0, last.1))?;
        assert_eq!(base.affected_by(&since)?.unnamed(), both, "{first:?}");
    }
    Ok(())
}

/// Breaks: leave them out of a trial; or run one that a record leads elsewhere.
#[test]
fn a_trial_runs_the_tests_that_start_their_own_program_by_no_name() -> Outcome {
    let base = starting_itself()?;
    let (clone, runner) = (base.program.path(), System::default());
    let lib = fs::read_to_string(clone.join(KIT_LIB))?;
    let laid = |text: &str| -> Outcome<Sha> {
        base.program.write(KIT_LIB, text)?;
        Ok(clone.commit_all("a change").parse()?)
    };
    let without = laid(&lib.replace("    10\n", "    30\n"))?;
    let commit = laid(&lib.replace("chosen(8, 9)", "chosen(18, 9)"))?;
    let tree = laid(&lib)?;
    let unnamed = |tree: &Sha| -> Outcome<Vec<String>> {
        let since = base.shelf.since(clone, (&base.commit, &commit), &runner)?;
        let picked = since.ok_or("no list")?.picked(tree, &runner)?;
        Ok(picked.unnamed().into_iter().map(str::to_owned).collect())
    };
    let both = UNNAMED;
    assert_eq!(unnamed(&tree)?, both, "without a list of the commit");
    base.lists(&commit)?;
    assert_eq!(unnamed(&tree)?, both);
    assert_eq!(unnamed(&without)?, both);

    base.record_of("shop::again", &[("nothing_names_it", &["pub fn makes("])])?;
    assert_eq!(unnamed(&without)?, both[..1]);
    Ok(())
}

/// Breaks: pick nothing for a change that no piece of code holds, or say nothing of why; pick less for a file that builds
/// everything; or anything for one that nobody reads.
#[test]
fn what_no_piece_holds_picks_by_who_is_built_with_it() -> Outcome {
    let base = Base::of(&FILES)?;
    let of_a_script = Change("made/three.txt", "three", "four");
    let one = "\"2024\"\n";
    let of_kit = [
        (
            Change("kit/Cargo.toml", one, "\"2024\"\ndescription = \"A kit\"\n"),
            "Cargo.toml",
        ),
        (of_a_script, "made/three.txt"),
    ];
    for (change, says) in of_kit {
        let found = base.affected(&change)?;
        let Picked::Some { tests, whole } = &found.picked else {
            return Err(format!("{found:?}").into());
        };
        assert_eq!((tests.len(), whole.len()), (22, 1), "{says}");
        assert!(whole.iter().all(|why| why.contains(says)), "{whole:?}");
    }
    let of_code = [
        (
            KIT_LIB,
            "pub mod far",
            "#![allow(unused)]\npub mod far",
            "allow",
        ),
        (
            KIT_LIB,
            "pub const MOST",
            "pub const const MOST",
            "does not read",
        ),
        ("yard/src/build.rs", "", "fn main() {}\n", "`main`"),
    ];
    for (file, old, new, says) in of_code {
        let found = base.affected(&Change(file, old, new))?;
        let what = found.picked.unlisted()?.what;
        assert!(what.contains(says), "{what}");
    }
    let profile = "\"3\"\n[profile.dev]\nopt-level = 1\n";
    let tall = "loud = { version = \"1.0.0\", features = [\"tall\"] }";
    let of_all = [
        Change("Cargo.toml", "\"3\"\n", profile),
        Change("yard/Cargo.toml", "loud = \"1.0.0\"", tall),
        Change(".config/nextest.toml", "", "[profile.default]\n"),
        Change(
            ".cargo/config.toml",
            "\"vendor\"\n",
            "\"vendor\"\n[net]\nretry = 1\n",
        ),
        Change("more/Cargo.toml", "", "[package]\nname = \"more\"\n"),
    ];
    for change in of_all {
        let found = base.affected(&change)?;
        let says = format!("`{}`", change.0);
        assert!(
            matches!(&found.picked, Picked::All(why) if why.contains(&says)),
            "{found:?}"
        );
    }
    for file in ["scripts/run.sh", "shop/words.txt", ".gitattributes"] {
        let found = base.affected(&Change(file, "", "fn main() {}\n"))?;
        let (names, _) = found.picked.with_whole()?;
        assert!(names.is_empty(), "{file}: {names:?}");
    }
    let told = "\"2024\"\n# A kit.\nmetadata.kit = 1\n";
    let of_no_build = base.picked(&Change("kit/Cargo.toml", one, told))?;
    assert!(of_no_build.is_empty(), "{of_no_build:?}");
    let of_a_text = base.picked(&Change("README.md", "A kit", "One kit"))?;
    assert!(of_a_text.is_empty(), "{of_a_text:?}");
    Ok(())
}

/// Breaks: pick by a list that is not whole; take what the change's own list lacks for tests that are gone; or run every test
/// for it, or say that there is none.
#[test]
fn a_list_that_lacks_something_picks_every_test() -> Outcome {
    let base = Base::of(&FILES)?;
    let commit = &base.commit;
    let index = |lacks: &str| {
        Index::read(
            format!(
                r#"{{"commit":"{commit}","items":[],"tests":{{"commit":"{commit}","files":[],"left_out":[],"lacks":[{lacks}],"scripts":{{}},
                    "links":{{"packages":{{}},"pieces":[]}}}}}}"#
            )
            .as_bytes(),
        )
    };
    let change = Change("README.md", "A kit", "One kit");
    base.shelf.keep(&index("")?, None)?;
    let whole = base.affected(&change)?;
    assert!(matches!(&whole.picked, Picked::Some { tests, .. } if tests.is_empty()));
    let of_kit = Base::of(&FILES)?;
    let change = Change(KIT_LIB, "    10\n", "    30\n");
    let head = of_kit.head(&change, false)?;
    of_kit.lacks(&head)?;
    let names = of_kit.affected_by(&head)?.picked.one_by_one()?;
    assert_eq!(names, ["it_stands_alone", "the_program_runs"]);
    let more = Change(KIT_LIB, "    10\n", "    fn more() {}\n    10\n");
    let head = of_kit.head(&more, false)?;
    let no_list = of_kit.affected_by(&head)?.picked.unlisted()?;
    assert_eq!(no_list.lacks, None);
    of_kit.lacks(&head)?;
    let no_list = of_kit.affected_by(&head)?.picked.unlisted()?;
    assert_eq!(no_list.lacks.as_deref(), Some("`kit` does not compile."));
    base.shelf
        .keep(&index("\"`yard` does not compile\"")?, None)?;
    let found = base.affected_by(&whole.head)?;
    assert!(
        matches!(&found.picked, Picked::All(why) if why.contains("`yard` does not compile")),
        "{found:?}"
    );
    Ok(())
}

/// Breaks: list each file for each piece of code that names it, or for each build script that is built again for it, however many
/// that are.
#[test]
fn a_list_that_would_take_too_much_picks_every_test() -> Outcome {
    let manifest =
        "[package]\nname = \"wide\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let names = (0..1_001)
        .map(|n| format!("#[test]\nfn t{n}() {{\n    let _ = \"a.txt\";\n}}\n"));
    let names: String = names.collect();
    let named: Vec<String> = (0..1_001).map(|n| format!("of/{n}/a.txt")).collect();
    let named: Vec<(&str, &str)> = named.iter().map(|file| (file.as_str(), "")).collect();
    let prints = "fn main() {\n    for n in 0..1_000_001 {\n        println!(\"cargo::rerun-if-changed={n}\");\n    }\n}\n";
    let script = [("build.rs", prints)];
    let one = "#[test]\nfn it_stands() {}\n".to_owned();
    let why = "its code names files more than 1000000 times";
    for (code, more) in [(&names, &named[..]), (&one, &script)] {
        let files = [
            ("Cargo.toml", manifest),
            ("src/lib.rs", code),
            ("README.md", "A kit\n"),
        ];
        let base = Base::of(&[&files, more].concat())?;
        let found = base.affected(&Change("README.md", "A kit", "One kit"))?;
        assert!(
            matches!(&found.picked, Picked::All(all) if all.contains(why)),
            "{:?}",
            found.picked
        );
    }
    Ok(())
}

/// A package at the top, a workspace in `rust/` one of whose packages it uses, and a third by itself in `alone/`.
const APART: [(&str, &str); 20] = [
    (
        "Cargo.toml",
        "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nlent = { path = \"rust/lent\" }\nloud = { workspace = true }\n[workspace]\nexclude = [\"rust\", \"alone\", \"vendor\"]\n[workspace.dependencies]\nloud = \"1.0.0\"\n",
    ),
    ("src/lib.rs", "pub fn lends() -> u8 {\n    lent::one()\n}\n"),
    (
        "tests/top.rs",
        "#[test]\nfn a_top_lends() {\n    top::lends();\n}\n",
    ),
    (
        "rust/Cargo.toml",
        "[workspace]\nmembers = [\"lent\", \"made\", \"examples/shown\"]\nresolver = \"3\"\n",
    ),
    (
        "rust/lent/Cargo.toml",
        "[package]\nname = \"lent\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    ),
    ("rust/lent/src/lib.rs", "pub fn one() -> u8 {\n    1\n}\n"),
    ("rust/lent/tests/lent.rs", "#[test]\nfn it_is_lent() {}\n"),
    (
        "rust/made/Cargo.toml",
        "[package]\nname = \"made\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[[bin]]\nname = \"maker\"\npath = \"code/start.rs\"\n[[test]]\nname = \"checks\"\npath = \"checks/all.rs\"\n",
    ),
    ("rust/made/code/start.rs", "fn main() {}\n"),
    (
        "rust/made/checks/all.rs",
        "mod all {\n    mod more;\n}\n\n#[test]\nfn it_is_made() {}\n",
    ),
    (
        "rust/made/checks/all/more.rs",
        "#[test]\nfn more_is_made() {}\n",
    ),
    (
        "rust/examples/shown/Cargo.toml",
        "[package]\nname = \"shown\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    ),
    (
        "rust/examples/shown/src/main.rs",
        "fn main() {}\n\n#[test]\nfn it_is_shown() {}\n",
    ),
    (
        "alone/Cargo.toml",
        "[package]\nname = \"alone\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nloud = { workspace = true }\n[workspace.dependencies]\nloud = \"1.0.0\"\n",
    ),
    ("alone/src/lib.rs", "#[test]\nfn it_is_alone() {}\n"),
    (
        ".cargo/config.toml",
        "[source.crates-io]\nreplace-with = \"near\"\n[source.near]\ndirectory = \"vendor\"\n",
    ),
    (
        "vendor/loud/Cargo.toml",
        "[package]\nname = \"loud\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
    ),
    ("vendor/loud/src/lib.rs", ""),
    ("vendor/loud/.cargo-checksum.json", "{\"files\":{}}"),
    ("README.md", "Three workspaces.\n"),
];

impl Base {
    /// That of `files`, which hold workspaces in `rust/` and `alone/` beside the one at the top.
    fn apart(files: &[(&str, &str)]) -> Outcome<Base> {
        let program = Program::of(files)?;
        for folder in ["rust", "alone"] {
            program.lock_in(folder)?;
        }
        Base::of_program(program)
    }
}

/// Breaks: run every test, or none, for what one workspace alone is built or run by; leave out those of another workspace
/// whose code uses it; or take what one workspace asks of a package for what another one does.
#[test]
fn a_workspace_is_built_by_its_own_files() -> Outcome {
    let base = Base::apart(&APART)?;
    let of_rust = [
        "it_is_lent",
        "all::more::more_is_made",
        "it_is_made",
        "it_is_shown",
        "a_top_lends",
    ];
    let other = "version = 4\n\n[[package]]\nname = \"far\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n";
    let of_rust = BTreeSet::from(of_rust);
    let [alone, top] = ["it_is_alone", "a_top_lends"].map(|name| BTreeSet::from([name]));
    for (change, expected) in [
        (Change("rust/Cargo.lock", "version = 4\n", other), &of_rust),
        (
            Change(
                "rust/Cargo.toml",
                "resolver",
                "exclude = [\"far\"]\nresolver",
            ),
            &of_rust,
        ),
        (
            Change("rust/rust-toolchain.toml", "", "[toolchain]\n"),
            &of_rust,
        ),
        (Change("rust/.cargo/config.toml", "", "[build]\n"), &of_rust),
        (Change("alone/Cargo.lock", "version = 4\n", other), &alone),
        (Change("Cargo.lock", "version = 4\n", other), &top),
        // The one in `alone/` asks for it still.
        (
            Change("Cargo.toml", "loud = { workspace = true }\n", ""),
            &top,
        ),
    ] {
        let (names, whole) = base.affected(&change)?.picked.with_whole()?;
        let names: BTreeSet<&str> = names.iter().map(String::as_str).collect();
        assert_eq!(names, *expected, "{}: {whole:?}", change.0);
        assert!(!whole.is_empty(), "{}", change.0);
    }
    let everywhere =
        base.affected(&Change("rust-toolchain.toml", "", "[toolchain]\n"))?;
    let why = "`rust-toolchain.toml` differs, by which everything is built or run";
    assert_eq!(everywhere.picked, Picked::All(why.to_owned()));
    Ok(())
}

/// Breaks: guess the program of a new test by its folder, where the manifest gives it another place, or where the package itself
/// lies in a folder that has such a name; or name one by a workspace's folder.
#[test]
fn a_new_test_is_named_by_the_target_that_cargo_makes_of_its_file() -> Outcome {
    let base = Base::apart(&APART)?;
    // The compiler of the list leaves it out, so that its file alone tells its program.
    let new = "#[cfg(target_os = \"none\")]\n#[test]\nfn it_is_new() {}\n";
    for (file, before, test) in [
        (
            "rust/made/checks/all.rs",
            "#[test]",
            "made::checks it_is_new",
        ),
        (
            "rust/made/checks/all/more.rs",
            "#[test]",
            "made::checks all::more::it_is_new",
        ),
        (
            "rust/made/code/start.rs",
            "fn main",
            "made::bin/maker it_is_new",
        ),
        (
            "rust/examples/shown/src/main.rs",
            "#[test]",
            "shown::bin/shown it_is_new",
        ),
        ("alone/src/lib.rs", "#[test]", "alone it_is_new"),
    ] {
        let change = Change(file, before, &format!("{new}\n{before}"));
        let Picked::Some { tests, .. } = base.affected_compiled(&change)?.picked else {
            return Err(file.into());
        };
        let tests: Vec<String> = tests.into_iter().map(String::from).collect();
        assert!(tests.iter().any(|one| one == test), "{file}: {tests:?}");
    }
    Ok(())
}

/// Break: take two packages of one name for one, and leave out the tests of either.
#[test]
fn packages_of_one_name_pick_every_test() -> Outcome {
    let files = APART.map(|(file, text)| match file {
        "alone/Cargo.toml" => (file, text.replace("\"alone\"", "\"made\"")),
        _ => (file, text.to_owned()),
    });
    let base = Base::apart(&files.each_ref().map(|(file, text)| (*file, text.as_str())))?;
    let found = base.affected(&Change("README.md", "Three", "Some"))?;
    assert!(
        matches!(&found.picked, Picked::All(why) if why.contains("Several packages are named `made`")),
        "{found:?}"
    );
    Ok(())
}

/// Break: read the path of a changed file as git writes it in its text: in quotes, or with a tab behind it.
#[test]
fn a_changed_file_counts_whatever_its_name_is() -> Outcome {
    let odd = [
        "caf\u{e9}.rs",
        "\u{43a}\u{43e}\u{434}.rs",
        "two parts.rs",
        "a \"kit\".rs",
        "a\ttab.rs",
    ];
    let manifest = "[package]\nname = \"odd\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let (mut code, mut tests) = (String::new(), String::new());
    for (number, file) in odd.iter().enumerate() {
        code += &format!("#[path = {file:?}]\npub mod m{number};\n");
        tests += &format!("#[test]\nfn t{number}() {{\n    odd::m{number}::one();\n}}\n");
    }
    let paths = odd.map(|file| format!("src/{file}"));
    let one = "pub fn one() -> u8 {\n    1\n}\n";
    let own = paths.iter().map(|path| (path.as_str(), one));
    let own = own.chain([
        ("Cargo.toml", manifest),
        ("src/lib.rs", code.as_str()),
        ("tests/all.rs", tests.as_str()),
    ]);
    let base = Base::of(&own.collect::<Vec<_>>())?;
    for (number, path) in paths.iter().enumerate() {
        let change = Change(path, "    1", "    2");
        let head = base.head(&change, false)?;
        let names = base.affected_by(&head)?.picked.one_by_one()?;
        assert_eq!(names, [format!("t{number}")], "{path}");
        // The change leaves the calls and the lines as they were.
        let index = String::from_utf8(base.index.written()?)?;
        let index = index.replace(base.commit.as_str(), head.as_str());
        let asked = Asked {
            clone: base.program.path(),
            base: base.commit.clone(),
            head,
        };
        let index = Index::read(index.as_bytes())?;
        let reaches = index.reaches(&asked, None, &System::default())?;
        let changed: Vec<String> =
            reaches.changed.into_iter().map(|one| one.name).collect();
        assert_eq!(changed, [format!("m{number}::one")], "{path}");
    }
    Ok(())
}

/// The `Cargo.lock` by which a package `tool` below another workspace is one of its own.
const TOOL_LOCK: (&str, &str) = (
    "tool/Cargo.lock",
    "version = 4\n\n[[package]]\nname = \"tool\"\nversion = \"0.1.0\"\n",
);

/// Break: pick the tests that were read, though a crate that does not compile may hold others.
#[test]
fn a_crate_that_was_not_read_picks_every_test() -> Outcome {
    let broken = |(file, text)| match file {
        "yard/src/lib.rs" => (file, "fn broken() {\n    missing();\n}\n"),
        _ => (file, text),
    };
    let alone = |name| {
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n"
        )
    };
    let (top, tool) = (alone("top"), alone("tool"));
    let below = [
        ("Cargo.toml", &*top),
        ("src/lib.rs", "fn broken() {\n    missing();\n}\n"),
        ("README.md", "A kit\n"),
        ("tool/Cargo.toml", &*tool),
        TOOL_LOCK,
        ("tool/src/lib.rs", ""),
    ];
    for files in [&FILES.map(broken)[..], &below] {
        let base = Base::of(files)?;
        let found = base.affected(&Change("README.md", "A kit", "One kit"))?;
        assert!(
            matches!(&found.picked, Picked::All(why) if why.contains("was not read")),
            "{found:?}"
        );
    }
    Ok(())
}

/// Breaks: pick every test at each commit for a workspace that never compiles, beside the one whose tests are run; or say
/// nothing of a change of its code, though a test may start what is built of it.
#[test]
fn a_workspace_apart_that_is_not_read_leaves_the_picks() -> Outcome {
    // One lies beside the packages that were read, one inside of one.
    for folder in ["tool", "kit/tool"] {
        let [manifest, lock, code] = ["Cargo.toml", "Cargo.lock", "src/lib.rs"]
            .map(|file| format!("{folder}/{file}"));
        let apart = [
            (
                manifest.as_str(),
                "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nlaid = { path = \"laid\" }\n[workspace]\n",
            ),
            (lock.as_str(), TOOL_LOCK.1),
            (code.as_str(), ""),
        ];
        let base = Base::of(&[&FILES[..], &apart].concat())?;
        let index = String::from_utf8(base.index.written()?)?;
        assert!(
            index.contains(&format!("The code below `{folder}/` was not read")),
            "{index}"
        );
        let found = base.affected(&Change("README.md", "A kit", "One kit"))?;
        assert!(
            matches!(&found.picked, Picked::Some { tests, .. } if tests.is_empty()),
            "{found:?}"
        );
        let found = base.affected(&Change(&code, "", "pub fn new() {}\n"))?;
        assert_eq!(found.unread, [code]);
    }
    Ok(())
}

/// Breaks: leave out the package whose tests alone use the one that differs, or take in those that use that package.
#[test]
fn a_whole_package_takes_those_along_whose_tests_use_it() -> Outcome {
    let package = |name: &str, uses: &str| {
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{uses}"
        )
    };
    let [kit, yard, town] = [
        package("kit", ""),
        package("yard", "[dev-dependencies]\nkit = { path = \"../kit\" }\n"),
        package("town", "[dependencies]\nyard = { path = \"../yard\" }\n"),
    ];
    let base = Base::of(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"kit\", \"yard\", \"town\"]\nresolver = \"3\"\n",
        ),
        ("kit/Cargo.toml", &kit),
        (
            KIT_LIB,
            "pub use std::cmp::min as chosen;\n\npub fn alone() -> u8 {\n    1\n}\n",
        ),
        (KIT_KIT, "#[test]\nfn a_kit_stands() {}\n"),
        ("yard/Cargo.toml", &yard),
        ("yard/src/lib.rs", "pub fn stands() {}\n"),
        (
            "yard/tests/yard.rs",
            "#[test]\nfn a_yard_has_a_kit() {\n    assert!(kit::alone() > 0);\n}\n",
        ),
        ("town/Cargo.toml", &town),
        (
            "town/tests/town.rs",
            "#[test]\nfn a_town_has_a_yard() {\n    yard::stands();\n}\n",
        ),
        (
            "town/src/lib.rs",
            "pub fn stands() {\n    yard::stands();\n}\n",
        ),
    ])?;
    let described = kit.replace("\"2024\"\n", "\"2024\"\ndescription = \"A kit\"\n");
    let of_kit = base.affected(&Change("kit/Cargo.toml", &kit, &described))?;
    let Picked::Some { tests, .. } = &of_kit.picked else {
        return Err(format!("{of_kit:?}").into());
    };
    let names: Vec<&str> = tests.iter().map(|test| test.name.as_str()).collect();
    assert_eq!(names, ["a_kit_stands", "a_yard_has_a_kit"]);
    let of_a_name = Change(KIT_LIB, "cmp::min", "cmp::max");
    base.affected(&of_a_name)?.picked.unlisted()?;
    assert!(base.picked_compiled(&of_a_name)?.is_empty());
    Ok(())
}

/// Breaks: take a script that finds the folders above for a reader of its whole package, though it says what it is built
/// again for; or leave out what it reads in a folder above, or names in what it says.
#[test]
fn a_build_script_reads_what_it_says_that_it_is_built_again_for() -> Outcome {
    let base = Base::of(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"in/kit\"]\nresolver = \"3\"\n",
        ),
        (
            "in/kit/Cargo.toml",
            "[package]\nname = \"kit\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
        (
            "in/kit/build.rs",
            "fn main() {
    println!(\"cargo::rerun-if-changed=build.rs\");
    println!(\"cargo::rerun-if-changed=forms/one.txt\");
    let home = std::env::var_os(\"CARGO_MANIFEST_DIR\").unwrap_or_default();
    let top = std::path::Path::new(&home).ancestors().nth(2);
    let sample = top.map(|top| top.join(\"sample\")).unwrap_or_default();
    println!(\"cargo::rerun-if-changed={}\", sample.display());
}
",
        ),
        (
            "in/kit/src/lib.rs",
            "#[test]\nfn a_note_is_read() {\n    assert!(!include_str!(\"../note.txt\").is_empty());\n}\n\n#[test]\nfn it_stands() {}\n",
        ),
        ("in/kit/note.txt", "a note\n"),
        ("in/kit/other.txt", "other\n"),
        ("in/kit/forms/one.txt", "a form\n"),
        ("sample/two.txt", "a sample\n"),
    ])?;
    let of_the_note = base.picked(&Change("in/kit/note.txt", "a ", "the "))?;
    assert_eq!(of_the_note, ["a_note_is_read"]);
    let of_none = base.picked(&Change("in/kit/other.txt", "other", "else"))?;
    assert!(of_none.is_empty(), "{of_none:?}");
    for file in ["in/kit/forms/one.txt", "sample/two.txt"] {
        let found = base.affected(&Change(file, "a ", "the "))?;
        assert!(
            matches!(&found.picked, Picked::Some { tests, whole } if tests.len() == 2 && whole.len() == 1),
            "{file}: {found:?}"
        );
    }
    Ok(())
}

/// Break: look for the callers of a macro that the compiler starts: who calls it does not name it in what is compiled.
#[test]
fn a_macro_of_the_compiler_s_picks_every_test() -> Outcome {
    let base = Base::of(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"makes\", \"kit\"]\nresolver = \"3\"\n",
        ),
        (
            "makes/Cargo.toml",
            "[package]\nname = \"makes\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n",
        ),
        (
            "makes/src/lib.rs",
            "use proc_macro::TokenStream;\n\n#[proc_macro]\npub fn one(_: TokenStream) -> TokenStream {\n    TokenStream::new()\n}\n",
        ),
        (
            "kit/Cargo.toml",
            "[package]\nname = \"kit\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nmakes = { path = \"../makes\" }\n",
        ),
        (
            "kit/src/lib.rs",
            "makes::one!();\n\n#[test]\nfn it_stands() {}\n",
        ),
    ])?;
    let found = base.affected(&Change("makes/src/lib.rs", "::new()", "::default()"))?;
    assert!(
        matches!(&found.picked, Picked::All(why) if why.contains("`makes/src/lib.rs`")),
        "{found:?}"
    );
    Ok(())
}

/// Break: take what the packages of the repository say of each other in the lock file for what others wrote.
#[test]
fn a_lock_file_picks_every_test_where_a_package_of_others_differs() -> Outcome {
    let base = Base::of(&FROM_GIT)?;
    let lock = "name = \"yard\"\nversion = \"0.1.0\"";
    let ours = Change("Cargo.lock", lock, "name = \"yard\"\nversion = \"0.2.0\"");
    assert!(base.picked(&ours)?.is_empty());
    let theirs = base.affected(&Change("Cargo.lock", "\"1.0.0\"", "\"1.0.1\""))?;
    assert!(
        matches!(&theirs.picked, Picked::All(why) if why.contains("`Cargo.lock`")),
        "{theirs:?}"
    );
    Ok(())
}

/// Breaks: leave out a test that no list has yet, or name it otherwise than its program does; pick one that is gone; or pick
/// anything beside it.
#[test]
fn a_new_test_is_picked_by_its_name_and_one_that_is_gone_is_not() -> Outcome {
    let base = Base::of(&FILES)?;
    let stands = "#[test]\nfn it_stands_alone() {\n    helped();\n}\n";
    let new = "#[test]\nfn it_is_new() {}\n";
    let inside = "#[cfg(test)]\nmod within {\n    #[test]\n    fn it_is_new() {}\n}\n\npub const MOST";
    for (change, program, name) in [
        (
            Change(KIT_KIT, "fn helped", &format!("{new}\nfn helped")),
            "kit::kit",
            "it_is_new",
        ),
        (
            Change("kit/tests/other/main.rs", "", new),
            "kit::other",
            "it_is_new",
        ),
        (
            Change("kit/tests/kit/deep.rs", "", new),
            "kit::kit",
            "deep::it_is_new",
        ),
        (
            Change(KIT_LIB, "pub const MOST", inside),
            "kit",
            "within::it_is_new",
        ),
        (
            Change(
                "shop/src/bin/two.rs",
                "",
                &format!("fn main() {{}}\n\n{new}"),
            ),
            "shop::bin/two",
            "it_is_new",
        ),
        (
            Change("shop/src/one.rs", "", new),
            "shop::bin/shop",
            "one::it_is_new",
        ),
    ] {
        base.affected(&change)?.picked.unlisted()?;
        let found = base.affected_compiled(&change)?;
        assert_eq!(found.known.len(), 23, "{program} {name}");
        let Picked::Some { tests, .. } = found.picked else {
            return Err(format!("{program}: all").into());
        };
        let new = Test {
            program: program.to_owned(),
            name: name.to_owned(),
        };
        assert_eq!(tests, [new]);
    }
    let gone = Change(KIT_KIT, stands, "");
    let found = base.affected(&gone)?;
    assert_eq!(found.known.len(), 21);
    found.picked.unlisted()?;
    let found = base.affected_compiled(&gone)?;
    assert_eq!(found.known.len(), 21);
    assert!(found.picked.one_by_one()?.is_empty());
    Ok(())
}

/// Breaks: take code that the compiler left out where the index was made for code that no test runs, though the change is compiled
/// there too, an `impl` without an item and a `use` among it, also where the line that brings in its file tells it; take one that
/// it met for such, as one that names a module `cfg`; leave a test that it
/// left out from those of its package, and say so neither there nor elsewhere; pick others for a change of that test; or tell a
/// test as left out that runs for an earlier commit of the change.
#[test]
fn code_for_another_system_picks_every_test_of_its_package() -> Outcome {
    let elsewhere = "#[cfg(target_os = \"none\")]\npub fn elsewhere() -> u8 {\n    1\n}\n\n\
                     #[cfg(target_os = \"none\")]\n#[test]\nfn it_runs_elsewhere() {\n    assert_eq!(elsewhere(), 1);\n}\n";
    let library = format!(
        "{KIT}\n{elsewhere}\n#[cfg(target_os = \"none\")]\nmod off;\npub mod names;\n"
    );
    let mut files = FILES.to_vec();
    for (file, text) in &mut files {
        if *file == KIT_LIB {
            *text = &library;
        }
    }
    let one = "pub use crate::near::Step as Other;\n";
    files.extend(["kit/src/off.rs", "kit/src/names.rs"].map(|file| (file, one)));
    let none = "#![cfg(target_os = \"none\")]\nuse kit::near::Step;\n";
    files.push(("kit/tests/none.rs", none));
    let base = Base::of(&files)?;
    for (file, many, whole) in [
        ("kit/src/off.rs", 23, 1),
        ("kit/src/names.rs", 0, 0),
        // The program has no test here.
        ("kit/tests/none.rs", 0, 1),
    ] {
        let (tests, why) = base
            .affected_compiled(&Change(file, "near", "far"))?
            .picked
            .with_whole()?;
        assert_eq!((tests.len(), why.len()), (many, whole), "{file}: {why:?}");
    }
    let found = base.affected_compiled(&Change(
        KIT_LIB,
        "    1\n}\n\n#[cfg",
        "    2\n}\n\n#[cfg",
    ))?;
    let Picked::Some { tests, whole } = &found.picked else {
        return Err(format!("{found:?}").into());
    };
    assert_eq!((tests.len(), whole.len()), (23, 1), "{found:?}");
    assert!(
        whole.iter().all(|why| why.contains("`elsewhere`")),
        "{whole:?}"
    );
    let marks = "pub trait Marks {}\n\n";
    let before = "pub fn writes";
    let elsewhere = "#[cfg(target_os = \"none\")]\n";
    for (new, many) in [
        (format!("{marks}impl Marks for Fake {{}}\n\n{before}"), 0),
        (
            format!(
                "pub mod cfg {{\n    pub struct Own;\n}}\n\n{marks}impl Marks for cfg::Own {{}}\n\n{before}"
            ),
            0,
        ),
        (format!("/// A cfg.\nuse std::fmt;\n\n{before}"), 0),
        (
            format!("{marks}{elsewhere}impl Marks for Fake {{}}\n\n{before}"),
            23,
        ),
        (format!("{elsewhere}use std::fmt;\n\n{before}"), 23),
        (
            format!(
                "#[cfg_attr(all(), cfg(target_os = \"none\"))]\nuse std::fmt;\n\n{before}"
            ),
            23,
        ),
        (format!("{elsewhere}pub fn new() {{}}\n\n{before}"), 23),
    ] {
        let found = base.affected_compiled(&Change(KIT_LIB, before, &new))?;
        assert_eq!(found.picked.with_whole()?.0.len(), many, "{new}");
    }
    let named = |one: &Test| one.name == "it_runs_elsewhere";
    assert!(tests.iter().any(named), "{found:?}");
    assert_eq!(
        (found.known.len(), found.left_out.len()),
        (23, 0),
        "{found:?}"
    );
    let other = base.affected(&Change(KIT_LIB, "drop(7)", "drop(27)"))?;
    let place = (KIT_LIB.to_owned(), "it_runs_elsewhere".to_owned());
    assert_eq!(
        (other.known.len(), other.left_out.into_keys().collect()),
        (22, vec![place])
    );
    let itself = base.picked(&Change(KIT_LIB, "elsewhere(), 1", "elsewhere(), 2"))?;
    assert_eq!(itself, ["it_runs_elsewhere"]);
    let gone = "#[cfg(target_os = \"none\")]\n#[test]\nfn it_runs_elsewhere() {\n    assert_eq!(elsewhere(), 1);\n}\n";
    let none = base.picked(&Change(KIT_LIB, gone, ""))?;
    assert!(none.is_empty(), "{none:?}");
    let clone = base.program.path();
    let laid = |text: &str| -> Outcome<Sha> {
        base.program.write(KIT_LIB, text)?;
        Ok(clone.commit_all("a change").parse()?)
    };
    let differs = library.replace("    1\n}\n\n#[cfg", "    2\n}\n\n#[cfg");
    let differs = differs.replace(before, &format!("pub fn new() {{}}\n\n{before}"));
    let commit = laid(&differs)?;
    let since = laid(&differs.replace("drop(7)", "drop(27)"))?;
    base.affected_by(&since)?.picked.unlisted()?;
    base.shelf.keep(&base.program.index_of(&commit)?, None)?;
    let found = base.affected_by(&since)?;
    assert!(found.known.iter().any(named), "{found:?}");
    assert!(found.left_out.is_empty(), "it runs: {found:?}");
    Ok(())
}

/// Breaks: leave out what new code changes for the code that stood there; or count what no test can meet yet, such as an
/// implementation of whose two types it reaches one.
#[test]
fn new_code_is_run_by_the_tests_that_reach_what_it_is_for() -> Outcome {
    let base = Base::of(&FILES)?;
    let before = "pub fn writes";
    let (disk, fake) = ("a_disk_is_written", "a_fake_is_written");
    for (new, tests) in [
        (
            "impl Drop for Fake {\n    fn drop(&mut self) {}\n}\n",
            vec![fake],
        ),
        (
            // Its trait is asked, not itself.
            "impl Fake {\n    pub fn put(&self) -> u8 {\n        9\n    }\n}\n",
            vec![],
        ),
        (
            "impl Store for u8 {\n    fn put(&self) -> u8 {\n        9\n    }\n}\n",
            vec![disk, fake],
        ),
        (
            "pub struct New;\nimpl Store for New {\n    fn put(&self) -> u8 {\n        9\n    }\n}\n",
            vec![],
        ),
        (
            "pub trait Halves {\n    fn half(&self) -> u8;\n}\nimpl Halves for Fake {\n    fn half(&self) -> u8 {\n        9\n    }\n}\n",
            vec![],
        ),
        ("pub fn new() -> u8 {\n    9\n}\n", vec![]),
        (
            "impl From<Size> for Fake {\n    fn from(_: Size) -> Fake {\n        Fake\n    }\n}\n",
            vec![],
        ),
        (
            "impl From<Turned> for Never {\n    fn from(_: Turned) -> Never {\n        Never\n    }\n}\n",
            vec!["an_error_is_turned"],
        ),
    ] {
        let new = format!("{new}\n{before}");
        let found = base.picked_compiled(&Change(KIT_LIB, before, &new))?;
        assert_eq!(found, tests, "{new}");
    }
    let own = "        2\n    }\n";
    let twice = format!("{own}\n    fn twice(&self) -> u8 {{\n        9\n    }}\n");
    let uncalled = base.picked_compiled(&Change(KIT_LIB, own, &twice))?;
    assert!(uncalled.is_empty(), "{uncalled:?}");
    Ok(())
}

/// Breaks: read a text on a stack that its nesting outgrows, whatever that is made of, and the process ends; or one so long
/// that no stack fits it; or keep the text of each macro call apart from those around it, minutes for a file of 120 KB.
#[test]
fn code_of_any_depth_is_read_or_asks_for_its_list() -> Outcome {
    let base = Base::of(&FILES)?;
    let (before, body) = ("pub fn writes", "    10\n");
    for (opens, inside, closes, deep, is_read) in [
        ("(1>", "1", ")", 3_000, true),
        ("match a { _ => ", "1", " }", 3_000, true),
        ("!", "true", "", 3_000, true),
        ("return ", "1", "", 3_000, true),
        ("|| ", "1", "", 3_000, true),
        ("a = ", "1", "", 3_000, true),
        ("1 + ", "1", "", 3_000, true),
        ("", "a", ".b()", 3_000, true),
        ("if a {} else ", "{}", "", 3_000, true),
        ("[", "1", "]", 3_000, true),
        ("dbg!(", "1", ")", 30_000, true),
        ("a!(", "1", ")", 30_000, false),
        ("<", "1", "", 12_000, false),
        ("(1>", "1", ")", 60_000, false),
        ("match a { _ => ", "1", " }", 50_000, false),
        ("!", "true", "", 200_000, false),
    ] {
        let [opens, closes] = [opens, closes].map(|one| one.repeat(deep));
        let new = format!("    {opens}{inside}{closes};\n{body}");
        let found = base.affected(&Change(KIT_LIB, body, &new))?;
        let of = format!("{deep} times {opens:.20}{closes:.20}");
        match is_read {
            true => assert_eq!(found.picked.one_by_one()?.len(), 2, "{of}"),
            false => drop(found.picked.unlisted()?),
        }
    }
    for (deep, says) in [(100, "`mod a`"), (12_000, "does not read")] {
        let modules = ["mod a { ", "}"].map(|one| one.repeat(deep)).concat();
        let new = format!("{modules}\n\n{before}");
        let found = base.affected(&Change(KIT_LIB, before, &new))?;
        let what = found.picked.unlisted()?.what;
        assert!(what.contains(says), "{deep} modules: {what}");
    }
    Ok(())
}

/// Breaks: hold a change against its own base alone; take a list that is not there for one without a change; ask for an
/// index of the change; take the farther of two lists, also where it alone has a record and tells no fewer tests; or let go of the
/// lists that open requests need, a stranger's among them; or fail for a record or a list that is damaged, also where it may
/// not be removed.
#[test]
fn a_shelf_holds_a_change_against_the_nearest_commit_that_has_a_list() -> Outcome {
    let program = Program::of(&FILES)?;
    let first = program.indexed()?;
    program.write("README.md", "Two kits and a shop.\n")?;
    let base: Sha = program.path().commit_all("the base").parse()?;
    program.write("shop/src/main.rs", "fn main() {}\n")?;
    let head: Sha = program.path().commit_all("a change").parse()?;
    let tree = program
        .path()
        .run(&["rev-parse", "HEAD^{tree}"])
        .trim()
        .parse()?;
    let state = tempfile::tempdir()?;
    let shelf = Shelf::of(state.path(), &"a/shop".parse()?);
    let picked = |shelf: &Shelf| {
        shelf.picked(program.path(), (&base, &head), &tree, &System::default())
    };
    assert_eq!(picked(&shelf)?, None);
    shelf.keep(&first, None)?;
    shelf.keep(&program.index_of(&head)?, Some(first.commit()))?;
    shelf.keep_only(&[head.clone()].into(), &BTreeMap::new())?;
    let affected = picked(&shelf)?.ok_or("no list")?;
    assert_eq!((&affected.since, &affected.head), (first.commit(), &tree));
    let Picked::Some { tests, .. } = &affected.picked else {
        return Err(format!("{affected:?}").into());
    };
    let names: Vec<&str> = tests.iter().map(|test| test.name.as_str()).collect();
    assert_eq!(names, ["the_program_runs"]);

    let theirs = shelf.stranger_s(7);
    theirs.keep(&program.index_of(&head)?, Some(first.commit()))?;
    shelf.keep_only(&BTreeSet::new(), &[(7, head.clone())].into())?;
    let told = picked(&theirs)?.ok_or("no list for a stranger's")?;
    assert_eq!(told.since, *first.commit());

    shelf.keep(&program.index_of(&base)?, None)?;
    let nearer = picked(&shelf)?.ok_or("no list")?;
    assert_eq!(nearer.since, base, "both have one");

    shelf.keep_record(&Record {
        version: RECORD,
        commit: first.commit().clone(),
        functions: Vec::new(),
        tests: BTreeMap::new(),
        skipped: BTreeSet::new(),
    })?;
    let recorded = picked(&shelf)?.ok_or("no list")?;
    assert_eq!(recorded.since, base, "an older record tells no fewer");

    let folder = state.path().join("indexes/a/shop");
    let record = folder.join(format!("{}.ran-1.gz", first.commit()));
    let whole = fs::read(&record)?;
    for (bytes, mode) in [(&whole[..whole.len() / 2], 0o500), (&[], 0o700)] {
        fs::write(&record, bytes)?;
        fs::set_permissions(&folder, Permissions::from_mode(mode))?;
        let without = picked(&shelf)?.ok_or("no list")?;
        assert_eq!(without.since, base, "a damaged record is none");
    }
    let list = folder.join(format!("{base}.tests-6.gz"));
    assert!(list.is_file(), "{}", list.display());
    fs::write(&list, [])?;
    let farther = picked(&shelf)?.ok_or("no list")?;
    assert_eq!(farther.since, *first.commit(), "a damaged list is let go");
    Ok(())
}

/// Break: take a file that a commit lists for one that is not there, where the clone lacks its content: a changed function
/// picks no test then.
#[test]
fn a_file_whose_content_the_clone_lacks_is_an_error_and_not_gone() -> Outcome {
    const CHANGED: &str = "shop/src/main.rs";
    for is_before in [true, false] {
        let program = Program::of(&FILES)?;
        let first = program.indexed()?;
        program.write(CHANGED, "fn main() {}\n")?;
        program.path().commit_all("a change");
        let id = |of: &str| program.path().run(&["rev-parse", of]);
        let tree: Sha = id("HEAD^{tree}").parse()?;
        let state = tempfile::tempdir()?;
        let shelf = Shelf::of(state.path(), &"a/shop".parse()?);
        shelf.keep(&first, None)?;
        let side = if is_before { "HEAD~1" } else { "HEAD" };
        let content = id(&format!("{side}:{CHANGED}"));
        let (folder, rest) = content.split_at(2);
        let objects = program.path().join(".git/objects");
        fs::remove_file(objects.join(folder).join(rest))?;

        let picked = shelf.picked(
            program.path(),
            (first.commit(), first.commit()),
            &tree,
            &System::default(),
        );
        let why = picked.err().ok_or("it is picked for")?.to_string();
        assert!(why.contains(CHANGED), "{why}");
    }
    Ok(())
}

/// Breaks: look at the code of a test alone, and not at the files that it reads; take each `..` for a path; pick a package
/// for a file that its code takes in as it is compiled; or count such a file for that code alone, though another test reads
/// it as it runs.
#[test]
fn a_file_is_run_by_the_tests_that_read_it() -> Outcome {
    let base = Base::of(&FILES)?;
    let both = ["a_file_is_taken_in", "the_same_file_is_read"];
    for (file, tests) in [
        ("yard/one.txt", &["a_text_of_the_yard_is_read"][..]),
        ("kit/src/told.txt", &["a_text_is_taken_in"]),
        ("yard/texts/two.txt", &["a_folder_of_the_yard_is_read"]),
        ("yard/texts/new.txt", &["a_folder_of_the_yard_is_read"]),
        ("kit/tests/both.txt", &both),
    ] {
        let found = base.picked(&Change(file, "", "another\n"))?;
        assert_eq!(found, tests, "{file}");
    }
    Ok(())
}

/// Breaks: leave out a test that reads the manifests of the workspace, and by them all code; or take a text that says the
/// name of what reads them for one.
#[test]
fn a_test_that_reads_the_workspace_is_run_by_any_of_its_code() -> Outcome {
    let base = Base::of(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"kit\", \"yard\"]\nresolver = \"3\"\n",
        ),
        (
            "kit/Cargo.toml",
            "[package]\nname = \"kit\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
        (
            "kit/src/lib.rs",
            "pub struct MetadataCommand;\n\n#[test]\nfn all_is_read() {\n    drop(MetadataCommand);\n}\n\n#[test]\nfn it_is_named() {\n    assert_ne!(\"MetadataCommand\", \"\");\n}\n",
        ),
        (
            "yard/Cargo.toml",
            "[package]\nname = \"yard\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
        ("yard/src/lib.rs", "pub fn stands() {}\n"),
    ])?;
    let found = base.picked(&Change("yard/src/lib.rs", "{}", "{\n    drop(1);\n}"))?;
    assert_eq!(found, ["all_is_read"]);
    Ok(())
}

/// Breaks: leave out a text that looks like a comment, or its depth; a comment that a macro or a derive reads; or count one
/// that nothing reads, or how the code is laid out.
#[test]
fn a_piece_counts_as_it_stands_with_the_comments_that_code_may_read() -> Outcome {
    let base = Base::of(&FILES)?;
    for (old, new, tests) in [
        ("// one", "// two", &["a_note_is_read"][..]),
        ("\n  two\n", "\n    two\n", &["a_note_is_read"]),
        ("/// Its size.", "/// Its width.", &["a_paper_is_made"]),
        ("/// Helps.", "/// Helps more.", &["a_help_is_read"]),
        ("pub fn alone", "/// Ten.\npub fn alone", &[]),
        ("    10\n", "    // Ten.\n    10\n", &[]),
        ("    fails()?;\n", "    fails(\n    )?;\n", &[]),
    ] {
        assert_eq!(
            base.picked_compiled(&Change(KIT_LIB, old, new))?,
            tests,
            "{old}"
        );
    }
    Ok(())
}

/// Breaks: follow the calls of a test past what it ran; miss what it ran by a way that no call shows; forget a function that
/// no test ran, or a type that a function names which ran; or pick no test that the record lacks.
#[test]
fn a_test_is_picked_by_what_it_ran() -> Outcome {
    let base = Base::of(&FILES)?;
    let put = "impl Store for Disk {\n    fn put(&self) -> u8 {";
    base.record(&[
        ("a_disk_is_written", &["pub fn writes(", put]),
        ("a_fake_is_written", &["pub fn writes("]),
        ("a_step_is_gone", &["pub fn steps("]),
        ("one_is_chosen", &["pub fn chooses(", "    pub fn go("]),
        ("a_type_is_made", &[]),
        ("it_stands_alone", &[]),
    ])?;
    let near = "kit/src/near.rs";
    let of_disk = "1\n    }\n}\n\npub struct Fake";
    let changed = of_disk.replacen('1', "21", 1);
    for (change, tests) in [
        (
            Change(KIT_LIB, of_disk, &changed),
            &["a_disk_is_written"][..],
        ),
        (Change(near, "11", "31"), &["one_is_chosen"]),
        (
            Change(KIT_LIB, "        3\n", "        23\n"),
            &["a_disk_is_written", "a_fake_is_written"],
        ),
        (
            Change(KIT_LIB, "pub wide", "#[doc(hidden)]\n    pub wide"),
            &["a_type_is_made"],
        ),
        (
            Change(KIT_LIB, "    10\n", "    30\n"),
            &["it_stands_alone", "the_program_runs"],
        ),
        (Change(KIT_LIB, "drop(7)", "drop(27)"), &["a_lock_is_held"]),
    ] {
        assert_eq!(base.picked_compiled(&change)?, tests, "{}", change.1);
    }
    Ok(())
}

/// Breaks: hold a trial against main alone, so that one which takes back all that its commit brought picks nothing, and any other
/// what the whole commit picks; go past what the tests of main ran; or drop a test that the commit's list alone knows.
#[test]
fn a_trial_picks_what_it_changes_of_its_commit() -> Outcome {
    let base = Base::of(&FILES)?;
    let (clone, runner) = (base.program.path(), System::default());
    let lib = fs::read_to_string(clone.join(KIT_LIB))?;
    let of_disk = "1\n    }\n}\n\npub struct Fake";
    let brings = |lib: &str| lib.replace(of_disk, &of_disk.replacen('1', "21", 1));
    let laid = |text: &str| -> Outcome<Sha> {
        base.program.write(KIT_LIB, text)?;
        Ok(clone.commit_all("a change").parse()?)
    };
    let more = lib.replace("    10\n", "    30\n");
    let [taken, main] = [laid(&more)?, laid(&lib)?];
    let commit = laid(&brings(&more))?;
    let picked = |tree: &Sha| -> Outcome<Vec<String>> {
        let since = base.shelf.since(clone, (&base.commit, &commit), &runner)?;
        match since.ok_or("no list")?.picked(tree, &runner)?.picked {
            Picked::Some { tests, .. } => {
                Ok(tests.into_iter().map(|test| test.name).collect())
            }
            all => Err(format!("{all:?}").into()),
        }
    };
    let both = ["a_disk_is_written", "it_stands_alone", "the_program_runs"];
    assert_eq!(picked(&main)?, both, "without a list of the commit");

    base.lists(&commit)?;
    assert_eq!(picked(&main)?, both);
    assert_eq!(picked(&taken)?, both[..1]);
    base.program.write(KIT_LIB, &lib)?;
    base.record(&[
        ("a_disk_is_written", &["pub fn writes("]),
        (
            "a_step_is_gone",
            &["impl Store for Disk {\n    fn put(&self) -> u8 {"],
        ),
    ])?;
    assert!(!picked(&taken)?.contains(&both[0].to_owned()));

    // Such as one that a macro makes: main's list can't tell that the commit brings it.
    let own = "a_macro_brings_it";
    base.lists_as(&commit, &[(both[0], own)])?;
    assert!(picked(&taken)?.contains(&own.to_owned()));
    Ok(())
}

/// Breaks: hold a change against the last commit with a record, and so run the tests of all that main brought since; or
/// leave a record aside for a newer list that tells more tests.
#[test]
fn an_older_record_decides_where_it_tells_fewer_tests() -> Outcome {
    let mut base = Base::of(&FILES)?;
    let recorded = base.commit.clone();
    let change = Change(KIT_LIB, "        3\n", "        23\n");
    let by_code = base.picked(&change)?;
    assert_eq!(by_code, ["a_disk_is_written", "a_fake_is_written"]);
    base.record(&[
        ("a_disk_is_written", &["pub fn writes("]),
        ("a_fake_is_written", &[]),
        ("a_step_is_gone", &["pub fn steps("]),
        ("one_is_chosen", &["pub fn chooses(", "    pub fn go("]),
        ("a_type_is_made", &[]),
        ("it_stands_alone", &[]),
    ])?;

    let goes_on = |base: &mut Base, file: &str, text: &str| -> Outcome {
        base.program.write(file, text)?;
        base.commit = base.program.path().commit_all("main goes on").parse()?;
        base.lists(&base.commit)
    };
    goes_on(&mut base, "README.md", "A kit.\n")?;
    let affected = base.affected(&change)?;
    assert_eq!(affected.since, recorded);
    assert_eq!(base.picked(&change)?, ["a_disk_is_written"]);

    let lib = fs::read_to_string(base.program.path().join(KIT_LIB))?;
    let more = lib.replacen("    10\n", "    30\n", 1);
    goes_on(&mut base, KIT_LIB, &more)?;
    let near = fs::read_to_string(base.program.path().join("kit/src/near.rs"))?;
    goes_on(&mut base, "kit/src/near.rs", &near.replace("11", "31"))?;
    let affected = base.affected(&change)?;
    assert_eq!(affected.since, base.commit);
    assert_eq!(base.picked(&change)?, by_code);
    Ok(())
}

/// Breaks: hold a trial against main alone, which knows neither a function that the commit adds nor who calls it; say of a
/// commit whose list lacks something that it has none; or pass over what no list tells of the commit where the trial takes it back.
#[test]
fn a_trial_of_new_code_picks_by_the_list_of_its_commit() -> Outcome {
    let base = Base::of(&FILES)?;
    let old = "pub fn alone() -> u8 {\n    10\n}\n";
    let new = |value: u8| {
        format!(
            "pub fn alone() -> u8 {{\n    more()\n}}\n\nfn more() -> u8 {{\n    {value}\n}}\n"
        )
    };
    let commit = base.head(&Change(KIT_LIB, old, &new(44)), true)?;
    let tree = base.head(&Change(KIT_LIB, old, &new(45)), false)?;
    let runner = System::default();
    let since =
        base.shelf
            .since(base.program.path(), (&base.commit, &commit), &runner)?;
    let found = since.ok_or("no list")?.picked(&tree, &runner)?;
    let names = found.picked.one_by_one()?;
    assert_eq!(names, ["it_stands_alone", "the_program_runs"]);
    base.lacks(&commit)?;
    let since =
        base.shelf
            .since(base.program.path(), (&base.commit, &commit), &runner)?;
    let found = since.ok_or("no list")?.picked(&tree, &runner)?;
    let no_list = found.picked.unlisted()?;
    assert!(no_list.lacks.is_some(), "{no_list:?}");
    let rest = "        fn new() {}\n        drop(7)";
    let commit = base.head(&Change(KIT_LIB, "        drop(7)", rest), false)?;
    for has_list in [false, true] {
        if has_list {
            base.lists(&commit)?;
        }
        let since =
            base.shelf
                .since(base.program.path(), (&base.commit, &commit), &runner)?;
        let taken_back = since.ok_or("no list")?.picked(&base.commit, &runner)?;
        taken_back.picked.unlisted()?;
    }
    Ok(())
}

/// Breaks: ask for the list of a change whose last commit has one, though it changes the bodies of functions alone since; tell
/// what differs since that commit, or what the commit brought, alone; do without a list where more differs; take a later one
/// that is not whole; or call a file unread that the change itself names.
#[test]
fn a_change_is_told_by_way_of_its_last_commit_that_has_a_list() -> Outcome {
    let base = Base::of(&FILES)?;
    let clone = base.program.path();
    let laid = |text: &str| -> Outcome<Sha> {
        base.program.write(KIT_LIB, text)?;
        Ok(clone.commit_all("a change").parse()?)
    };
    let alone = "pub fn alone() -> u8 {\n    10\n}\n";
    let more = "pub fn alone() -> u8 {\n    more()\n}\n\nfn more() -> u8 {\n    include_str!(\"more.txt\").len() as u8\n}\n";
    let lib = fs::read_to_string(clone.join(KIT_LIB))?.replace(alone, more);
    base.program.write("kit/src/more.txt", "more\n")?;
    let commit = laid(&lib)?;
    base.shelf.keep(&base.program.index_of(&commit)?, None)?;
    let since = laid(&lib.replace("drop(7)", "drop(27)"))?;
    let found = base.affected_by(&since)?;
    assert_eq!((&found.since, &found.head), (&base.commit, &since));
    assert!(found.unread.is_empty(), "the change names it: {found:?}");
    let names = found.picked.one_by_one()?;
    assert_eq!(
        names,
        ["a_lock_is_held", "it_stands_alone", "the_program_runs"]
    );
    let deeper = laid(&lib.replace("drop(7)", "drop(7);\n        fn new() {}"))?;
    assert_eq!(base.affected_by(&deeper)?.picked.unlisted()?.lacks, None);
    for one in [&since, &deeper] {
        base.lacks(one)?;
    }
    assert_eq!(base.affected_by(&since)?.picked.one_by_one()?, names);
    let no_list = base.affected_by(&deeper)?.picked.unlisted()?;
    assert!(no_list.lacks.is_some(), "{no_list:?}");
    Ok(())
}

/// Breaks: ask main which files of a trial no code names: one that the trial takes back is none there, and one that the commit alone
/// brings is.
#[test]
fn a_trial_tells_the_unread_files_that_it_changes_itself() -> Outcome {
    let mut files = FILES.to_vec();
    files.extend([("notes/one.txt", "one\n"), ("notes/two.txt", "one\n")]);
    let base = Base::of(&files)?;
    let (clone, runner) = (base.program.path(), System::default());
    let laid = |one: &str, two: &str| -> Outcome<Sha> {
        base.program.write("notes/one.txt", one)?;
        base.program.write("notes/two.txt", two)?;
        Ok(clone.commit_all("notes").parse()?)
    };
    let commit = laid("two\n", "two\n")?;
    let tree = laid("one\n", "two\n")?;
    let unread = || -> Outcome<Vec<String>> {
        let since = base.shelf.since(clone, (&base.commit, &commit), &runner)?;
        Ok(since.ok_or("no list")?.picked(&tree, &runner)?.unread)
    };
    assert_eq!(unread()?, ["notes/one.txt"], "without a list of the commit");
    base.lists(&commit)?;
    assert_eq!(unread()?, ["notes/one.txt"]);
    Ok(())
}

/// The packages of [`Workspace`], each with what its manifest says beside its name.
struct Workspace<'t> {
    top: &'t str,
    kit: &'t str,
    yard: &'t str,
    shop: &'t str,
    makes: &'t str,
    edition: &'t str,
}

/// `yard` asks for `loud` as the workspace says it, and `kit` for nothing.
const PLAIN: Workspace<'_> = Workspace {
    top: "loud = \"1.0.0\"\n",
    kit: "",
    yard: "[dependencies]\nloud.workspace = true\n",
    shop: "",
    makes: "[lib]\nproc-macro = true\n",
    edition: "\"2024\"\n",
};

const LOUD: &str = "[dependencies]\nloud.workspace = true\n";

impl Workspace<'_> {
    /// Its files, with one test in each package but the macros'.
    fn files(&self) -> Vec<(String, String)> {
        let mut files = vec![
            (
                "Cargo.toml".to_owned(),
                format!(
                    "[workspace]\nmembers = [\"kit\", \"yard\", \"shop\", \"makes\"]\nresolver = \"3\"\n[workspace.dependencies]\n{}",
                    self.top
                ),
            ),
            (
                ".cargo/config.toml".to_owned(),
                "[source.crates-io]\nreplace-with = \"near\"\n[source.near]\ndirectory = \"vendor\"\n".to_owned(),
            ),
        ];
        let packages = [
            ("kit", self.kit),
            ("yard", self.yard),
            ("shop", self.shop),
            ("makes", self.makes),
        ];
        for (name, says) in packages {
            files.push((
                format!("{name}/Cargo.toml"),
                format!(
                    "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = {}{says}",
                    self.edition
                ),
            ));
            let text = match name {
                "makes" => String::new(),
                _ => format!("#[test]\nfn a_{name}_stands() {{}}\n"),
            };
            files.push((format!("{name}/src/lib.rs"), text));
        }
        for (folder, name, version) in [
            ("loud", "loud", "1.0.0"),
            ("loud-2", "loud", "2.0.0"),
            ("deep", "deep", "1.0.0"),
        ] {
            files.push((
                format!("vendor/{folder}/Cargo.toml"),
                format!(
                    "[package]\nname = \"{name}\"\nversion = \"{version}\"\nedition = \"2024\"\n[features]\ntall = []\n"
                ),
            ));
            files.push((format!("vendor/{folder}/src/lib.rs"), String::new()));
            files.push((
                format!("vendor/{folder}/.cargo-checksum.json"),
                "{\"files\":{}}".to_owned(),
            ));
        }
        files
    }

    fn base(&self) -> Outcome<Base> {
        let files = self.files();
        let files: Vec<(&str, &str)> = files
            .iter()
            .map(|(file, text)| (&**file, &**text))
            .collect();
        Base::of(&files)
    }
}

/// Breaks: take a dependency that comes or goes for a change of what is built, where another package asks for the same one all
/// along; or a line of the workspace that no package names.
#[test]
fn a_plain_dependency_that_another_package_has_too_picks_by_the_code_alone() -> Outcome {
    let base = PLAIN.base()?;
    let edition = "\"2024\"\n";
    for (file, table) in [
        ("kit/Cargo.toml", "dependencies"),
        ("shop/Cargo.toml", "dev-dependencies"),
    ] {
        let text = format!("{edition}[{table}]\nloud.workspace = true\n");
        let found = base.affected(&Change(file, edition, &text))?;
        assert!(found.unread.is_empty(), "{file}: {found:?}");
        assert!(
            matches!(&found.picked, Picked::Some { tests, .. } if tests.is_empty()),
            "{file}: {found:?}"
        );
    }
    let unused =
        "loud = \"1.0.0\"\ndeep = { version = \"1.0.0\", features = [\"tall\"] }\n";
    let found = base.picked(&Change("Cargo.toml", "loud = \"1.0.0\"\n", unused))?;
    assert!(found.is_empty(), "{found:?}");

    let both = Workspace { kit: LOUD, ..PLAIN }.base()?;
    let found = both.picked(&Change("kit/Cargo.toml", LOUD, ""))?;
    assert!(found.is_empty(), "{found:?}");
    Ok(())
}

/// Breaks: take a package for one that asks for the dependency all along, though it may not be built, asks for another
/// kind, is built for the machine that compiles, or asks on one side alone; or a dependency for one that no change of a
/// feature reaches, though it stands with its own, in two versions, or in the repository.
#[test]
fn a_dependency_that_may_change_what_is_built_picks_whole_packages() -> Outcome {
    let optional = "[dependencies]\nloud = { workspace = true, optional = true }\n";
    let for_a_system = "[target.'cfg(unix)'.dependencies]\nloud.workspace = true\n";
    let tall = "[dependencies]\nloud = { workspace = true, features = [\"tall\"] }\n";
    let for_tests = "[dev-dependencies]\nloud.workspace = true\n";
    let for_a_build = "[build-dependencies]\nloud.workspace = true\n";
    let with = |yard| Workspace { yard, ..PLAIN };
    let older = Workspace {
        edition: "\"2021\"\n",
        ..PLAIN
    };
    let of_a_macro =
        "[lib]\nproc-macro = true\n[dependencies]\nkit = { path = \"../kit\" }\n";
    let yard_s =
        "[lib]\nproc-macro = true\n[dependencies]\nyard = { path = \"../yard\" }\n";
    let builds = "[build-dependencies]\nkit = { path = \"../kit\" }\n";
    let mut base = PLAIN.base()?;
    let two = "loud = \"1.0.0\"\nmore = { package = \"loud\", version = \"2.0.0\" }\n";
    for (why, workspace, says) in [
        ("another's is optional", with(optional), LOUD),
        ("another's is for one system", with(for_a_system), LOUD),
        ("another's is for its tests", with(for_tests), LOUD),
        ("another's is for its build", with(for_a_build), LOUD),
        ("nobody else has it", with(""), LOUD),
        ("it is for a build", with(for_a_build), for_a_build),
        ("it is optional", PLAIN, optional),
        ("it is for one system", PLAIN, for_a_system),
        ("it has a feature", PLAIN, tall),
        (
            "a macro uses its package",
            Workspace {
                makes: of_a_macro,
                ..PLAIN
            },
            LOUD,
        ),
        (
            "a macro uses the other",
            Workspace {
                makes: yard_s,
                ..PLAIN
            },
            LOUD,
        ),
        (
            "a build uses its package",
            Workspace {
                shop: builds,
                ..PLAIN
            },
            LOUD,
        ),
        (
            "a macro marked by its kind uses its package",
            Workspace {
                makes: "[lib]\ncrate-type = [\"proc-macro\"]\n[dependencies]\nkit = { path = \"../kit\" }\n",
                ..PLAIN
            },
            LOUD,
        ),
        (
            "a macro marked by the older word uses its package",
            Workspace {
                makes: "[lib]\nproc_macro = true\n[dependencies]\nkit = { path = \"../kit\" }\n",
                ..older
            },
            LOUD,
        ),
        (
            "a macro marked by its kind in the older word uses its package",
            Workspace {
                makes: "[lib]\ncrate_type = [\"proc-macro\"]\n[dependencies]\nkit = { path = \"../kit\" }\n",
                ..older
            },
            LOUD,
        ),
        (
            "a build uses its package by the older word",
            Workspace {
                shop: "[build_dependencies]\nkit = { path = \"../kit\" }\n",
                ..older
            },
            LOUD,
        ),
        (
            "a build for one system uses its package",
            Workspace {
                shop: "[target.'cfg(unix)'.build-dependencies]\nkit = { path = \"../kit\" }\n",
                ..PLAIN
            },
            LOUD,
        ),
        (
            "there are two versions",
            Workspace {
                top: two,
                shop: "[dependencies]\nmore.workspace = true\n",
                ..PLAIN
            },
            LOUD,
        ),
        (
            "it is the repository's",
            Workspace {
                top: "loud = { path = \"makes\", package = \"makes\" }\n",
                ..PLAIN
            },
            LOUD,
        ),
    ] {
        base.with(&workspace)?;
        let edition = workspace.edition;
        let text = format!("{edition}{says}");
        let change = Change("kit/Cargo.toml", edition, &text);
        let found = base.affected(&change)?;
        let whole = match &found.picked {
            Picked::All(why) => why.contains("`kit/Cargo.toml`"),
            Picked::Some { tests, whole } => {
                whole.len() == 1 && tests.iter().any(|test| test.program == "kit")
            }
            Picked::Unlisted(_) => false,
        };
        assert!(whole, "{why}: {found:?}");
    }
    let deep = "deep = \"1.0.0\"\n";
    let top = format!("loud = \"1.0.0\"\n{deep}");
    let named = Workspace {
        top: &top,
        shop: "[dev_dependencies]\ndeep.workspace = true\n",
        ..older
    };
    let tall = "deep = { version = \"1.0.0\", features = [\"tall\"] }\n";
    base.with(&named)?;
    let found = base.affected(&Change("Cargo.toml", deep, tall))?;
    assert!(matches!(found.picked, Picked::All(_)), "{found:?}");
    Ok(())
}

/// Breaks: take a package from git for one of a registry.
#[test]
fn a_dependency_from_git_picks_whole_packages() -> Outcome {
    let (own, taken) = (
        "[dependencies]\nwide = { git",
        "[dependencies]\nwide.workspace = true\n",
    );
    let files = FROM_GIT.map(|(file, text)| {
        let text = match (file, text.split_once(own)) {
            ("Cargo.toml", _) => format!(
                "{text}[workspace.dependencies]\nwide = {{ git = \"https://example.invalid/wide\", rev = \"1111111111111111111111111111111111111111\" }}\n"
            ),
            ("kit/Cargo.toml", Some((above, _))) => above.to_owned(),
            (_, Some((above, _))) => format!("{above}{taken}"),
            ("Cargo.lock", _) => {
                text.replacen("version = \"0.1.0\"\ndependencies = [\"wide\"]\n", "version = \"0.1.0\"\n", 1)
            }
            _ => text.to_owned(),
        };
        (file, text)
    });
    let base = Base::of(&files.each_ref().map(|(file, text)| (*file, &**text)))?;
    let edition = "\"2024\"\n";
    let text = format!("{edition}{taken}");
    let found = base.affected(&Change("kit/Cargo.toml", edition, &text))?;
    assert!(
        matches!(&found.picked, Picked::Some { tests, whole } if whole.len() == 1
            && tests.iter().any(|test| test.program == "kit")),
        "{found:?}"
    );
    Ok(())
}

/// Break: look for another package that asks for the dependency on the side of the change alone.
#[test]
fn a_dependency_that_another_package_lets_go_picks_whole_packages() -> Outcome {
    let base = PLAIN.base()?;
    let kit = "[package]\nname = \"kit\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    base.program
        .write("kit/Cargo.toml", &format!("{kit}{LOUD}"))?;
    let found = base.affected(&Change("yard/Cargo.toml", LOUD, ""))?;
    let Picked::Some { tests, .. } = &found.picked else {
        return Err(format!("{found:?}").into());
    };
    let names: Vec<&str> = tests.iter().map(|test| test.name.as_str()).collect();
    assert_eq!(names, ["a_kit_stands", "a_yard_stands"]);
    Ok(())
}

/// Breaks: pick nothing for a manifest whose build stays, though a test reads it, by its name or by asking cargo; or take
/// the word of cargo's command for it where cargo is not asked.
#[test]
fn a_manifest_picks_the_tests_that_read_it() -> Outcome {
    let mut files = PLAIN.files();
    files.push((
        "shop/tests/shop.rs".to_owned(),
        "use std::process::Command;

#[test]
fn cargo_is_asked() {
    let asked = Command::new(env!(\"CARGO\")).arg(\"metadata\").output();
    assert!(asked.is_ok());
}

#[test]
fn a_manifest_is_read() {
    assert!(!include_str!(\"../../kit/Cargo.toml\").is_empty());
}

#[test]
fn a_word_is_said() {
    assert_ne!(\"metadata\", \"\");
}
"
        .to_owned(),
    ));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(file, text)| (&**file, &**text))
        .collect();
    let base = Base::of(&files)?;
    let edition = "\"2024\"\n";
    let text = format!("{edition}{LOUD}");
    let found = base.picked(&Change("kit/Cargo.toml", edition, &text))?;
    assert_eq!(found, ["a_manifest_is_read", "cargo_is_asked"]);
    let unused = "loud = \"1.0.0\"\ndeep = \"1.0.0\"\n";
    let found = base.picked(&Change("Cargo.toml", "loud = \"1.0.0\"\n", unused))?;
    assert_eq!(found, ["cargo_is_asked"]);
    Ok(())
}

/// Breaks: pick a package for an example, which no run of its tests starts; leave out a test that starts one; or let an example
/// go whose own tests run, or a new test of one.
#[test]
fn an_example_picks_the_tests_that_start_one() -> Outcome {
    let shown = "#![allow(unused)]\n\nfn main() {\n    println!(\"1\");\n}\n";
    let with_test = format!("{shown}\n#[test]\nfn it_is_tested() {{}}\n");
    let mut files = PLAIN.files();
    let own = [
        ("kit/examples/shown.rs", shown),
        ("kit/examples/more/main.rs", shown),
        (
            "yard/tests/yard.rs",
            "#[test]\nfn an_example_is_started() {\n    assert_ne!([\"run\", \"--example\", \"shown\"].len(), 0);\n}\n",
        ),
        ("shop/examples/tested.rs", &with_test),
    ];
    files.extend(own.map(|(file, text)| (file.to_owned(), text.to_owned())));
    for (file, text) in &mut files {
        if file == "shop/Cargo.toml" {
            text.push_str("[[example]]\nname = \"tested\"\ntest = true\n");
        }
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(file, text)| (&**file, &**text))
        .collect();
    let base = Base::of(&files)?;
    for (file, old, new) in [
        ("kit/examples/shown.rs", "\"1\"", "\"2\""),
        ("kit/examples/shown.rs", "allow(unused)", "warn(unused)"),
        ("kit/examples/new.rs", "", shown),
    ] {
        let found = base.picked_compiled(&Change(file, old, new))?;
        assert_eq!(found, ["an_example_is_started"], "{file}");
    }
    let of_example = |name: &str| Test {
        program: "shop::example/tested".to_owned(),
        name: name.to_owned(),
    };
    let tested = Change("shop/examples/tested.rs", "allow(unused)", "warn(unused)");
    let found = base.affected_compiled(&tested)?;
    assert!(
        matches!(&found.picked, Picked::Some { tests, whole } if whole.len() == 1
            && tests.contains(&of_example("it_is_tested"))
            && tests.iter().any(|test| test.name == "a_shop_stands")),
        "{found:?}"
    );
    let part = "#[test]\nfn it_is_new() {}\n";
    let part = Change("shop/examples/tested/part.rs", "", part);
    let found = base.affected_compiled(&part)?;
    assert!(
        matches!(&found.picked, Picked::Some { tests, .. } if tests.contains(&of_example("part::it_is_new"))),
        "{found:?}"
    );
    Ok(())
}

/// Breaks: keep to a test's own package though its path leads up from what the code puts in.
#[test]
fn a_path_that_leads_up_from_what_is_put_in_may_end_at_any_file() -> Outcome {
    let mut files = PLAIN.files();
    let own = [
        (
            "kit/tests/kit.rs",
            "#[test]
fn a_neighbour_is_read() {
    let name = \"yard\";
    let path = format!(\"{}/../{}/last.txt\", env!(\"CARGO_MANIFEST_DIR\"), name);
    assert!(std::fs::read(path).is_ok());
}

#[test]
fn another_s_neighbour_is_read() {
    let name = \"yard\";
    let path = format!(\"{}/../../{}/last.txt\", env!(\"CARGO_MANIFEST_DIR\"), name);
    assert!(std::fs::read(path).is_err());
}

#[test]
fn it_is_read_from_a_folder() {
    let (folder, name) = (\"src\", \"yard\");
    let path = format!(\"{}/{}/../../{}/last.txt\", env!(\"CARGO_MANIFEST_DIR\"), folder, name);
    assert!(std::fs::read(path).is_ok());
}
",
        ),
        ("yard/last.txt", "last\n"),
    ];
    files.extend(own.map(|(file, text)| (file.to_owned(), text.to_owned())));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(file, text)| (&**file, &**text))
        .collect();
    let base = Base::of(&files)?;
    let found = base.picked(&Change("yard/last.txt", "", "other\n"))?;
    assert_eq!(
        found,
        [
            "a_neighbour_is_read",
            "another_s_neighbour_is_read",
            "it_is_read_from_a_folder"
        ]
    );
    Ok(())
}

/// Breaks: leave out a test that puts the path of a file together, though its text says the folder or how the path ends; or say
/// nothing of a file that no code names.
#[test]
fn a_file_whose_path_is_put_together_picks_by_what_the_code_says_of_it() -> Outcome {
    let mut files = PLAIN.files();
    let own = [
        (
            "kit/tests/kit.rs",
            "#[test]
fn a_folder_is_said() {
    let name = 1;
    assert!(std::fs::read(format!(\"texts/deep/{name}.txt\")).is_ok());
}

#[test]
fn an_end_is_said() {
    let folder = [\"wor\", \"ds\"].concat();
    assert!(std::fs::read(format!(\"{folder}/last.txt\")).is_ok());
}

#[test]
fn nothing_is_said() {
    let name = 1;
    assert!(std::fs::read(format!(\"{name}.txt\")).is_ok());
}
",
        ),
        ("kit/texts/deep/1.txt", "one\n"),
        ("kit/words/last.txt", "last\n"),
        ("kit/1.txt", "one\n"),
    ];
    files.extend(own.map(|(file, text)| (file.to_owned(), text.to_owned())));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(file, text)| (&**file, &**text))
        .collect();
    let base = Base::of(&files)?;
    for (file, picks, unread) in [
        ("kit/texts/deep/1.txt", &["a_folder_is_said"][..], &[][..]),
        ("kit/words/last.txt", &["an_end_is_said"], &[]),
        ("kit/1.txt", &[], &["kit/1.txt"]),
    ] {
        let change = Change(file, "", "other\n");
        let found = base.affected(&change)?;
        assert_eq!(found.unread, unread, "{file}");
        let Picked::Some { tests, whole } = found.picked else {
            return Err(format!("{file}: all").into());
        };
        let names: Vec<&str> = tests.iter().map(|test| test.name.as_str()).collect();
        assert_eq!((names.as_slice(), whole.len()), (picks, 0), "{file}");
    }
    Ok(())
}

/// Breaks: leave out a test whose code means something else by a name since the change, or one that a macro makes.
#[test]
fn a_name_that_the_compiler_finds_elsewhere_picks_who_writes_it() -> Outcome {
    let kit = format!(
        "{KIT}
pub mod calls;

impl Fake {{
    pub fn size(&self) -> u8 {{
        1
    }}
}}

pub struct Held(pub Fake);

impl std::ops::Deref for Held {{
    type Target = Fake;

    fn deref(&self) -> &Fake {{
        &self.0
    }}
}}
"
    );
    let tests = format!(
        "{KIT_TESTS}
#[test]
fn a_held_one_is_sized() {{
    assert_eq!(Held(Fake).size(), 1);
}}

#[test]
fn a_glob_is_called() {{
    kit::calls::lets();
}}

macro_rules! cases {{
    ($($name:ident)*) => {{
        $(
            #[test]
            fn $name() {{}}
        )*
    }};
}}

cases! {{ case_one case_two }}
"
    );
    let mut files = FILES.to_vec();
    for (file, text) in &mut files {
        match *file {
            KIT_LIB => *text = &kit,
            KIT_KIT => *text = &tests,
            _ => {}
        }
    }
    files.push((
        "kit/src/calls.rs",
        "use crate::far::*;\n\npub fn lets() -> Step {\n    drop(1_u8);\n    Step\n}\n",
    ));
    let base = Base::of(&files)?;
    let of_a_macro = Change(KIT_KIT, "case_two }", "case_two case_three }");
    let what = base.affected(&of_a_macro)?.picked.unlisted()?.what;
    assert!(what.contains("`cases!`"), "{what}");
    let own = "impl Held {\n    pub fn size(&self) -> u8 {\n        9\n    }\n}\n\npub struct Held";
    let glob = "pub fn drop(_: u8) {\n    panic!()\n}\n\npub struct Step;";
    for (change, tests) in [
        (
            Change(KIT_LIB, "pub struct Held", own),
            ["a_held_one_is_sized"],
        ),
        (
            Change("kit/src/far.rs", "pub struct Step;", glob),
            ["a_glob_is_called"],
        ),
    ] {
        base.affected(&change)?.picked.unlisted()?;
        assert_eq!(base.picked_compiled(&change)?, tests);
    }
    let cases = ["case_one", "case_three", "case_two"];
    assert_eq!(base.picked_compiled(&of_a_macro)?, cases);
    Ok(())
}

/// Breaks: take a change of a function's body for one that no other code can notice, though the body holds an item, calls a
/// macro that may write one, stands under a macro, or gives a value that may choose a type; or take code that runs as others
/// are compiled for code that its callers run.
#[test]
fn a_body_that_reaches_outside_of_itself_asks_for_its_list() -> Outcome {
    let edition = "version = \"0.1.0\"\nedition = \"2024\"\n";
    let [kit, makes, writes, yard] = [
        ("kit", "[dependencies]\nmakes = { path = \"../tests/makes\" }\n[build-dependencies]\nyard = { path = \"../yard\" }\n"),
        ("makes", "[lib]\nproc-macro = true\n[dependencies]\nwrites = { path = \"../../writes\" }\n"),
        ("writes", ""),
        ("yard", ""),
    ]
    .map(|(name, says)| format!("[package]\nname = \"{name}\"\n{edition}{says}"));
    let base = Base::of(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"kit\", \"tests/makes\", \"writes\", \"yard\"]\nresolver = \"3\"\n",
        ),
        ("kit/Cargo.toml", &kit),
        ("kit/build.rs", "fn main() {\n    drop(yard::forms());\n}\n"),
        (
            KIT_LIB,
            "macro_rules! own {
    ($value:expr) => {
        $value
    };
}

pub fn plain() -> u8 {
    1
}

pub fn calls() -> u8 {
    own!(2)
}

pub const fn sizes() -> usize {
    3
}

#[makes::same]
pub fn made() -> u8 {
    4
}

pub fn holds() -> u8 {
    fn inside() -> u8 {
        5
    }
    inside()
}
",
        ),
        (
            KIT_KIT,
            "#[test]
fn it_is_plain() {
    assert!(kit::plain() > 0);
}

#[test]
fn nothing_is_met() {}
",
        ),
        ("tests/makes/Cargo.toml", &makes),
        (
            "tests/makes/src/lib.rs",
            "use proc_macro::TokenStream;

#[proc_macro_attribute]
pub fn same(_: TokenStream, code: TokenStream) -> TokenStream {
    writes::notes();
    code
}
",
        ),
        ("writes/Cargo.toml", &writes),
        ("writes/src/lib.rs", "pub fn notes() {\n    drop(1);\n}\n"),
        ("yard/Cargo.toml", &yard),
        ("yard/src/lib.rs", "pub fn forms() -> u8 {\n    1\n}\n"),
    ])?;
    let body = "    1\n";
    for new in ["    21\n", "    assert!(true);\n    1\n"] {
        let found = base.picked(&Change(KIT_LIB, body, new))?;
        assert_eq!(found, ["it_is_plain"], "{new}");
    }
    for (file, old, new) in [
        (KIT_LIB, body, "    impl Drop for Own {}\n    1\n"),
        (KIT_LIB, body, "    own!(1)\n"),
        (KIT_LIB, body, "    assert!({ impl Own {} true });\n    1\n"),
        (KIT_LIB, "own!(2)", "own!(22)"),
        (KIT_LIB, "    3\n", "    23\n"),
        (KIT_LIB, "    4\n", "    24\n"),
        (KIT_LIB, "        5\n", "        25\n"),
    ] {
        let what = base
            .affected(&Change(file, old, new))?
            .picked
            .unlisted()?
            .what;
        assert!(what.contains(KIT_LIB), "{new}: {what}");
    }
    for change in [
        Change(
            "tests/makes/src/lib.rs",
            "    code\n",
            "    drop(1);\n    code\n",
        ),
        Change("writes/src/lib.rs", "drop(1)", "drop(2)"),
        Change("yard/src/lib.rs", "    1\n", "    2\n"),
    ] {
        let found = base.affected_compiled(&change)?.picked;
        assert!(
            matches!(&found, Picked::All(why) if why.contains(change.0)),
            "{found:?}"
        );
    }
    Ok(())
}
