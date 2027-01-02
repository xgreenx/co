//! The index out of the compiler's lists. A program of two crates is compiled once with this toolchain, and each test
//! changes a copy of it.

use std::{
    collections::BTreeSet,
    error::Error,
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::{
        PermissionsExt as _,
        symlink,
    },
    path::Path,
    process::{
        Command,
        Output,
    },
    sync::LazyLock,
    time::Duration,
};

use co_callers::{
    Asked,
    Bounds,
    Build,
    Changed,
    CompileError,
    Compiler,
    Feature,
    Index,
    Limits,
    Meant,
    NoPart,
    NoWorkspace,
    Opened,
    Reaches,
    ReadBy,
    Readers,
    Shelf,
    USUAL,
    Whose,
};
use co_core::{
    CommandRunner,
    Done,
    RunError,
    SANDBOX,
    Sha,
    System,
};
use co_fixtures::github::Repo as _;
use tempfile::TempDir;

use crate::{
    Told as _,
    contracts::{
        Linked as _,
        Machine,
    },
};

#[cfg(target_os = "macos")]
mod macos;

pub(crate) type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const LEND: &str = "mod inner;
pub use inner::Cup;

pub trait Whole {
    fn whole(&self) -> u8;
}

impl Whole for u16 {
    fn whole(&self) -> u8 {
        12
    }
}

impl Whole for u8 {
    fn whole(&self) -> u8 {
        10
    }
}

pub fn add(handler: fn()) {
    handler();
}

#[macro_export]
macro_rules! routes {
    ($($path:path),*) => { $( $crate::add($path); )* }
}
";

const INNER: &str = "use std::fmt;

pub struct Cup(pub u8);

impl Cup {
    pub fn sip(&self) -> u8 {
        self.0 + 20
    }
}

impl fmt::Display for Cup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, \"30\")
    }
}
";

const SHOP: &str = "use lend::{Cup, Whole};
use std::sync::LazyLock;

pub const SIZE: u8 = 40;
pub const MOST: u8 = 41;
pub static TABLE: [u8; 1] = [42];

pub mod left {
    pub struct Kept(pub u8);
    impl Kept {
        pub fn read(&self) -> u8 {
            50
        }
    }
}

pub mod right {
    pub struct Kept(pub u8);
    impl Kept {
        pub fn read(&self) -> u8 {
            51
        }
    }
}

pub struct Sha;

impl From<Sha> for String {
    fn from(_: Sha) -> String {
        \"60\".to_owned()
    }
}

macro_rules! makes {
    ($name:ident, $number:expr) => {
        pub fn $name() -> u8 {
            $number + plain()
        }
    };
}

makes!(made, 70);

pub fn plain() -> u8 {
    80
}

pub fn over_lines(
    cup: &Cup,
    more: u8,
) -> u8 {
    cup.sip() + more
}

pub fn handler() {
    drop(90);
}

pub fn serve() {
    lend::routes!(handler);
}

pub fn sizes(size: u8) -> u8 {
    match size {
        SIZE => 1,
        _ => MOST + TABLE[0],
    }
}

pub fn sums(one: &impl Whole) -> u8 {
    one.whole()
}

fn make() -> Cup {
    Cup(1)
}

pub fn shown() -> String {
    let made = make();
    made.to_string()
}

pub fn turned() -> String {
    Sha.into()
}

#[cfg(target_os = \"none\")]
pub fn elsewhere() -> u8 {
    100
}

pub static LAZY: LazyLock<u8> = LazyLock::new(|| 130);

pub fn waits_for_it() -> u8 {
    *LAZY
}

mod apart {
    impl super::Sha {
        pub fn far(&self) -> u8 {
            140
        }
    }
}

pub fn goes_far() -> u8 {
    Sha.far()
}

#[derive(Clone)]
pub struct Lid;

pub fn in_closures(cups: &[Cup]) -> Vec<u8> {
    let _lid = Lid.clone();
    cups.iter().map(|_| (|| innermost())()).collect()
}

pub fn innermost() -> u8 {
    150
}

pub fn plain_text() -> String {
    String::from(\"160\")
}

pub trait Shut {
    fn shut(self) -> u8;
}

impl<T> Shut for std::sync::LockResult<T> {
    fn shut(self) -> u8 {
        170
    }
}

pub fn locks(lock: &std::sync::Mutex<u8>) -> u8 {
    lock.lock().shut()
}

pub const LEAST: u8 = 210;
pub const LAST: u8 = 211;

pub fn between(size: u8) -> bool {
    assert!(!matches!(size, LEAST | 1));
    match size {
        ..=LAST => true,
        _ => false,
    }
}

pub struct Holds<T>(T);

impl<T> Holds<T> {
    pub const FULL: u8 = 220;

    pub fn new(one: T) -> Holds<T> {
        drop(230);
        Holds(one)
    }

    pub fn is_full(&self, size: u8) -> bool {
        matches!(size, Self::FULL)
    }
}

pub fn holds(one: impl Whole) -> bool {
    Holds::new(one).is_full(1)
}

pub static BOTH: [&LazyLock<u8>; 1] = [&LAZY];

pub fn takes_any<T>(one: impl Into<u8>, _: T) -> u8 {
    one.into() + 190
}

pub fn gives_one(one: impl Into<u8>) -> u8 {
    takes_any(one, 1)
}

macro_rules! handed {
    (pub enum $args:ident { $($command:ident($of:ty)),+ }) => {
        #[derive(Subcommand)]
        pub enum $args { $($command($of)),+ }
    };
}

pub mod cli {
    use clap::{Parser, Subcommand};

    #[derive(Parser)]
    pub struct Cli {
        area: Area,
    }

    handed! {
        pub enum Area {
            Wait(WaitArgs)
        }
    }

    #[derive(Subcommand)]
    pub enum WaitArgs {
        Add(AddArgs),
    }

    pub struct AddArgs;

    impl AddArgs {
        pub fn run() -> u8 {
            200
        }
    }
}

pub fn starts() {
    std::thread::spawn(minds);
}

fn minds() {
    drop(240);
}

pub fn listens() {
    axum::Router
        .route(\"/cups\", axum::routing::get(lists))
        .route(
            \"/cups/{id}\",
            axum::routing::post(fills),
        );
}

fn lists() {
    drop(250);
}

fn fills() {
    drop(251);
}

pub mod brew {
    pub fn brew() -> u8 {
        110
    }
}
pub use brew::brew;

pub use std::cmp::*;
pub fn least(one: u8) -> u8 {
    min(one, 120)
}

pub fn leftmost() -> u8 {
    left::Kept(1).read()
}

pub fn depth() -> u8 {
    240
}

pub fn unrelated(one: Option<u8>) -> u8 {
    let depth = 3;
    if let Some(depth) = one {
        return depth;
    }
    depth
}

#[path = \"other/named.rs\"]
pub mod placed;

pub fn asks() -> u8 {
    placed::below::deep()
}

pub fn lowest(one: u8) -> u8 {
    one.min(130)
}

pub fn twice() -> u8 {
    let first = lowest(1);
    drop(first);
    drop(7);
    drop(8);
    lowest(2)
}
";

const MAIN: &str = "fn main() {
    shop::serve();
    shop::sizes(shop::made());
    shop::over_lines(&lend::Cup(1), 1);
    shop::sums(&1_u8);
    shop::shown();
    shop::turned();
    shop::leftmost();
    shop::brew();
    shop::least(1);
    shop::gives_one(1);
    shop::between(1);
    shop::holds(1_u8);
    shop::waits_for_it();
    shop::goes_far();
    shop::in_closures(&[]);
    shop::plain_text();
    shop::locks(&std::sync::Mutex::new(1));
    shop::starts();
    shop::listens();
}
";

const TEST: &str = "#[derive(clap::Parser)]
struct Typed {
    wait: shop::cli::WaitArgs,
}

#[test]
fn a_plain_one_is_told() {
    assert_eq!(shop::plain(), 80);
}
";

/// A crate of another repository, by the name and the functions of the real one.
const AXUM: &str = "pub struct Router;

impl Router {
    pub fn route(self, _: &str, _: ()) -> Router {
        self
    }
}

pub mod routing {
    pub fn get<H>(_: H) {}
    pub fn post<H>(_: H) {}
}
";

/// Another one, which hands on the derives of a third.
const CLAP: &str = "pub use clap_derive::{Parser, Subcommand};

pub trait Parser {}
pub trait Subcommand {}
";

const CLAP_DERIVE: &str = "use proc_macro::{TokenStream, TokenTree};

fn derived(of: &str, item: TokenStream) -> TokenStream {
    let mut words = item.into_iter().filter_map(|word| match word {
        TokenTree::Ident(word) => Some(word.to_string()),
        _ => None,
    });
    words.find(|word| word == \"struct\" || word == \"enum\");
    let name = words.next().unwrap();
    let code = format!(\"#[automatically_derived] impl ::clap::{of} for {name} {{}}\");
    code.parse().unwrap()
}

#[proc_macro_derive(Parser)]
pub fn parser(item: TokenStream) -> TokenStream {
    derived(\"Parser\", item)
}

#[proc_macro_derive(Subcommand)]
pub fn subcommand(item: TokenStream) -> TokenStream {
    derived(\"Subcommand\", item)
}
";

const FILES: [(&str, &str); 16] = [
    (
        "Cargo.toml",
        "[workspace]\nmembers = [\"lend\", \"shop\"]\nexclude = [\"axum\", \"clap\", \"clap_derive\"]\nresolver = \"3\"\n",
    ),
    (
        "lend/Cargo.toml",
        "[package]\nname = \"lend\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    ),
    (
        "shop/Cargo.toml",
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\naxum = { path = \"../axum\" }\nclap = { path = \"../clap\" }\nlend = { path = \"../lend\" }\n",
    ),
    (
        "axum/Cargo.toml",
        "[package]\nname = \"axum\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    ),
    ("axum/src/lib.rs", AXUM),
    (
        "clap/Cargo.toml",
        "[package]\nname = \"clap\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nclap_derive = { path = \"../clap_derive\" }\n",
    ),
    ("clap/src/lib.rs", CLAP),
    (
        "clap_derive/Cargo.toml",
        "[package]\nname = \"clap_derive\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n",
    ),
    ("clap_derive/src/lib.rs", CLAP_DERIVE),
    ("lend/src/lib.rs", LEND),
    ("lend/src/inner.rs", INNER),
    ("shop/src/lib.rs", SHOP),
    ("shop/src/other/named.rs", "pub mod below;\n"),
    (
        "shop/src/other/below.rs",
        "pub fn deep() -> u8 {\n    250\n}\n",
    ),
    ("shop/src/main.rs", MAIN),
    ("shop/tests/plain.rs", TEST),
];

/// What an index tells of code that no compiler read.
pub(crate) trait Lacks {
    /// Why nothing of the top folder was read.
    fn lacks(&self) -> Outcome<String>;
}

impl Lacks for Index {
    fn lacks(&self) -> Outcome<String> {
        let index = String::from_utf8(self.written()?)?;
        let told = index.split_once(r#""The code of the top folder was not read":""#);
        let (_, told) = told.ok_or("it compiled")?;
        Ok(told.split('"').next().unwrap_or_default().to_owned())
    }
}

/// A folder of code that a test writes.
pub(crate) trait Written {
    /// Writes `text` to `file` in it.
    fn put(&self, file: &str, text: &str) -> Outcome;

    /// Writes the `Cargo.lock` of the workspace in it, by the one that stands there.
    fn lock(&self) -> Outcome;
}

impl Written for Path {
    fn put(&self, file: &str, text: &str) -> Outcome {
        let path = self.join(file);
        fs::create_dir_all(path.parent().ok_or("no folder")?)?;
        Ok(fs::write(path, text)?)
    }

    fn lock(&self) -> Outcome {
        let made = Command::new(env!("CARGO"))
            .args(["metadata", "--offline", "--format-version", "1"])
            .current_dir(self)
            .output()?;
        assert!(
            made.status.success(),
            "{}",
            String::from_utf8_lossy(&made.stderr)
        );
        Ok(())
    }
}

/// The program in a clone, with the folder of its build.
pub(crate) struct Program {
    clone: TempDir,
    kept: TempDir,
}

impl Program {
    fn new() -> Outcome<Program> {
        Program::of(&FILES)
    }

    /// That of `files`, each with its text.
    pub(crate) fn of(files: &[(&str, &str)]) -> Outcome<Program> {
        Program::below("", files)
    }

    /// The same, whose workspace stands in `folder`.
    pub(crate) fn below(folder: &str, files: &[(&str, &str)]) -> Outcome<Program> {
        let program = Program {
            clone: tempfile::tempdir()?,
            kept: tempfile::tempdir()?,
        };
        program.clone.path().init("main");
        for (file, text) in files {
            program.write(file, text)?;
        }
        program.lock_in(folder)?;
        Ok(program)
    }

    pub(crate) fn lock(&self) -> Outcome {
        self.lock_in("")
    }

    /// Writes the `Cargo.lock` of the workspace in `folder`.
    pub(crate) fn lock_in(&self, folder: &str) -> Outcome {
        self.clone.path().join(folder).lock()
    }

    pub(crate) fn write(&self, file: &str, text: &str) -> Outcome {
        self.clone.path().put(file, text)
    }

    /// `co-callers compile` of the commit `commit`.
    pub(crate) fn compile(&self, commit: &str) -> Outcome<Output> {
        Ok(self.compiling(commit).output()?)
    }

    fn compiling(&self, commit: &str) -> Command {
        let mut compile = Command::new(env!("CARGO_BIN_EXE_co-callers"));
        compile
            .arg("compile")
            .arg(self.kept.path())
            .arg(commit)
            .arg(self.index())
            .current_dir(self.clone.path())
            // As GitHub's machines have it.
            .env("CARGO_TERM_COLOR", "always")
            .env("RUSTC", "rustc")
            .env("CO_CLIPPY", &*crate::CLIPPY);
        compile
    }

    /// Its build in this process.
    pub(crate) fn build(&self) -> Build<'_> {
        Build {
            clone: self.clone.path(),
            folder: self.kept.path(),
            program: env!("CARGO_BIN_EXE_co-callers").as_ref(),
            clippy: &crate::CLIPPY,
            compiler: Compiler::SERVES,
            toolchain: None,
            read_by: &USUAL,
            typescript: crate::NOWHERE.as_ref(),
            whose: Whose::Ours,
            opened: Opened::default(),
        }
    }

    /// Why no crate of `commit` was read, as its index tells it.
    fn lacks(&self, commit: &Sha) -> Outcome<String> {
        let machine = System::default();
        let compiled = self.build().run(commit, &machine)?;
        Index::of_compiled(self.path(), commit.clone(), &compiled, &machine)?.lacks()
    }

    /// Why the build of `commit` gives nothing.
    fn refused(&self, commit: &Sha) -> CompileError {
        let made = self.build().run(commit, &System::default()).map(drop);
        made.expect_err("it does not compile")
    }

    /// What the index of `commit` holds, made on `machine`.
    fn told_of(&self, commit: &Sha, machine: &Machine) -> Outcome<String> {
        let readers = Readers::of(self.build(), self.kept.path());
        Ok(String::from_utf8(
            readers.index(commit, machine)?.written()?,
        )?)
    }

    /// The files of the crates' facts.
    fn facts(&self) -> Outcome<Vec<std::path::PathBuf>> {
        let mut folders = vec![self.kept.path().join("target")];
        let mut found = Vec::new();
        while let Some(folder) = folders.pop() {
            for one in fs::read_dir(folder)? {
                let path = one?.path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|ending| ending == "facts") {
                    found.push(path);
                }
            }
        }
        Ok(found)
    }

    fn index(&self) -> std::path::PathBuf {
        self.kept.path().join("index.json")
    }

    /// The folder that its build is kept in.
    pub(crate) fn kept(&self) -> &Path {
        self.kept.path()
    }

    /// The clone.
    pub(crate) fn path(&self) -> &Path {
        self.clone.path()
    }

    /// The index of the clone as it is now.
    pub(crate) fn indexed(&self) -> Outcome<Index> {
        let commit = self.clone.path().commit_all("the program");
        self.index_of(&commit.parse()?)
    }

    /// The index of the clone as it is now, with the scripts that the programs in `place` read.
    pub(crate) fn indexed_with(&self, place: &Path) -> Outcome<Index> {
        let commit = self.clone.path().commit_all("the program").parse()?;
        let build = Build {
            typescript: place,
            ..self.build()
        };
        let index =
            Readers::of(build, self.kept.path()).index(&commit, &System::default());
        Ok(index?)
    }

    /// The index of `commit`.
    pub(crate) fn index_of(&self, commit: &Sha) -> Outcome<Index> {
        let made = self.compile(commit.as_str())?;
        let lists: Vec<_> = fs::read_dir(self.kept.path())?
            .flatten()
            .map(|one| one.path())
            .collect();
        assert!(
            made.status.success(),
            "{} {lists:?}",
            String::from_utf8_lossy(&made.stderr)
        );
        Ok(Index::read(fs::read(self.index())?.as_slice())?)
    }
}

/// The index of the program, which all tests read.
static INDEX: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let index = Program::new().and_then(|program| program.indexed());
    let index = index.expect("the program compiles");
    index.written().expect("an index")
});

/// What the program's index answers where `old` becomes `new` in `file`. The two make the same calls on the same lines, so
/// that the index of the program is that of the change's head too.
fn reaches(file: &str, old: &str, new: &str) -> Outcome<Reaches> {
    assert_eq!(old.matches('\n').count(), new.matches('\n').count());
    let clone = tempfile::tempdir()?;
    clone.path().init("main");
    for (file, text) in FILES {
        clone.path().put(file, text)?;
    }
    let base = clone.path().commit_all("the program");
    let text = fs::read_to_string(clone.path().join(file))?;
    assert_eq!(text.matches(old).count(), 1, "{old:?} stands there once");
    clone.path().put(file, &text.replace(old, new))?;
    let head = clone.path().commit_all("a change");
    let own = Index::read(INDEX.as_slice())?.commit().to_string();
    let index = String::from_utf8(INDEX.clone())?.replace(&own, &head);
    let asked = Asked {
        clone: clone.path(),
        base: base.parse()?,
        head: head.parse()?,
    };
    Ok(Index::read(index.as_bytes())?.reaches(&asked, None, &System::default())?)
}

/// The ways of the one name that the change changes.
fn way(file: &str, old: &str, new: &str) -> Outcome<(String, Vec<String>)> {
    let changed = reaches(file, old, new)?.changed;
    let [one] = <[Changed; 1]>::try_from(changed)
        .map_err(|changed| format!("not one name: {changed:?}"))?;
    Ok((one.name, one.ways.iter().map(|way| way.told()).collect()))
}

fn is(name: &str, way: &str) -> (String, Vec<String>) {
    (name.to_owned(), vec![way.to_owned()])
}

#[test]
fn a_handler_named_in_another_crates_macro_is_reached() -> Outcome {
    let found = way("shop/src/lib.rs", "drop(90)", "drop(91)")?;
    assert_eq!(found, is("handler", "Command shop: serve < main"));
    Ok(())
}

#[test]
fn a_function_whose_head_stands_on_several_lines_calls() -> Outcome {
    let found = way("lend/src/inner.rs", "self.0 + 20", "self.0 + 21")?;
    assert_eq!(
        found,
        is("inner::Cup::sip", "Command shop: over_lines < main")
    );
    Ok(())
}

#[test]
fn a_function_that_a_macro_makes_calls_and_is_called() -> Outcome {
    let found = way("shop/src/lib.rs", "    80\n", "    81\n")?;
    assert_eq!(found, is("plain", "Command shop: made < main"));
    let found = way("shop/src/lib.rs", "makes!(made, 70)", "makes!(made, 71)")?;
    assert_eq!(found, is("made", "Command shop: main"));
    let found = way("shop/src/lib.rs", "$number + plain()", "$number * plain()")?;
    assert_eq!(found, is("makes", "Command shop: made < main"));
    Ok(())
}

/// Break: take the types that the source names alone.
#[test]
fn a_type_that_a_function_holds_unnamed_reaches_it() -> Outcome {
    let changed = reaches("lend/src/inner.rs", "\"30\"", "\"31\"")?.changed;
    let callers: Vec<(&str, Vec<&str>)> = changed
        .iter()
        .map(|one| {
            let callers = one.callers.iter().map(|caller| caller.step.name.as_str());
            (one.name.as_str(), callers.collect())
        })
        .collect();
    let [("inner::Cup::fmt", callers)] = callers.as_slice() else {
        return Err(format!("{callers:?}").into());
    };
    assert!(callers.contains(&"shown"), "{callers:?}");
    Ok(())
}

/// Break: tell the types that a function writes alone, not one that comes back from a call.
#[test]
fn a_type_that_a_changed_function_holds_unnamed_is_told() -> Outcome {
    let named = |old: &str, new: &str| -> Outcome<Vec<String>> {
        let reaches = reaches("shop/src/lib.rs", old, new)?;
        let types = reaches
            .named
            .into_iter()
            .filter(|one| one.is_type)
            .map(|one| one.name);
        Ok(types.collect())
    };
    let held = named("    let made = make();", "    let made = (make());")?;
    assert_eq!(held, ["inner::Cup"]);
    Ok(())
}

/// Break: join by the bare name of a type.
#[test]
fn of_two_types_of_one_name_the_right_one_is_reached() -> Outcome {
    let found = way("shop/src/lib.rs", "            50\n", "            52\n")?;
    assert_eq!(
        found,
        is("left::Kept::read", "Command shop: leftmost < main")
    );
    let found = way("shop/src/lib.rs", "            51\n", "            53\n")?;
    assert_eq!(found, ("right::Kept::read".to_owned(), Vec::new()));
    Ok(())
}

/// Break: look for a static's name as code alone has it, not as another static does.
#[test]
fn a_static_behind_a_pointer_reaches_who_reads_it() -> Outcome {
    let changed = reaches(
        "shop/src/lib.rs",
        "LazyLock::new(|| 130)",
        "LazyLock::new(|| 131)",
    )?
    .changed;
    let callers = changed.iter().flat_map(|one| &one.callers);
    let callers: Vec<&str> = callers.map(|caller| caller.step.name.as_str()).collect();
    assert_eq!(callers, ["waits_for_it", "BOTH"]);
    Ok(())
}

#[test]
fn a_method_defined_apart_from_its_type_is_reached() -> Outcome {
    let found = way("shop/src/lib.rs", "            140\n", "            141\n")?;
    assert_eq!(
        found,
        is("apart::Sha::far", "Command shop: goes_far < main")
    );
    Ok(())
}

#[test]
fn a_call_in_a_closure_is_its_functions() -> Outcome {
    let found = way("shop/src/lib.rs", "    150\n", "    151\n")?;
    assert_eq!(found, is("innermost", "Command shop: in_closures < main"));
    Ok(())
}

/// Break: look for the type by the other name that the source has for it.
#[test]
fn the_one_type_of_a_trait_is_meant_by_any_name() -> Outcome {
    let (_, found) = way("shop/src/lib.rs", "        170\n", "        171\n")?;
    assert_eq!(found, ["Command shop: locks < main"]);
    Ok(())
}

/// Break: take what a function is generic over for its type.
#[test]
fn a_function_that_takes_any_type_is_reached() -> Outcome {
    let found = way("shop/src/lib.rs", "one.into() + 190", "one.into() + 191")?;
    assert_eq!(found, is("takes_any", "Command shop: gives_one < main"));
    Ok(())
}

/// Break: take what a type is generic over for the type of an `impl`.
#[test]
fn a_method_of_a_type_that_takes_any_type_is_reached() -> Outcome {
    let found = way("shop/src/lib.rs", "drop(230)", "drop(231)")?;
    assert_eq!(found, is("Holds::new", "Command shop: holds < main"));
    let found = way("shop/src/lib.rs", "FULL: u8 = 220", "FULL: u8 = 221")?;
    assert_eq!(
        found,
        is("Holds::FULL", "Command shop: Holds::is_full < holds < main")
    );
    Ok(())
}

/// Break: name it by the parser of a test, or pass over an enum that a macro defines.
#[test]
fn a_command_has_all_its_words() -> Outcome {
    let changed =
        reaches("shop/src/lib.rs", "            200\n", "            201\n")?.changed;
    let entries = changed
        .iter()
        .flat_map(|one| &one.ways)
        .map(|way| way.entry.name.as_str());
    assert_eq!(entries.collect::<Vec<_>>(), ["wait add"]);
    Ok(())
}

/// Break: leave the start of a thread out with the rest of the standard library.
#[test]
fn what_a_thread_begins_with_is_an_entry_point() -> Outcome {
    let (name, ways) = way("shop/src/lib.rs", "drop(240)", "drop(241)")?;
    assert_eq!(name, "minds");
    assert_eq!(
        ways,
        ["Task minds, untested: ", "Command shop: starts < main"]
    );
    Ok(())
}

/// Break: ask for the column of a call, which the compiler's lists leave out.
#[test]
fn what_a_server_is_given_is_a_route_there_too() -> Outcome {
    for (old, new, route) in [
        ("drop(250)", "drop(252)", "Route GET /cups, untested: "),
        (
            "drop(251)",
            "drop(252)",
            "Route POST /cups/{id}, untested: ",
        ),
    ] {
        let (_, ways) = way("shop/src/lib.rs", old, new)?;
        assert_eq!(ways.first().map(String::as_str), Some(route));
    }
    Ok(())
}

/// Break: follow a `use` into itself.
#[test]
fn a_function_named_like_its_module_is_reached() -> Outcome {
    let found = way("shop/src/lib.rs", "        110\n", "        111\n")?;
    assert_eq!(found, is("brew::brew", "Command shop: main"));
    Ok(())
}

/// Break: look for the crate of a `use …::*` through that `use` itself.
#[test]
fn a_function_beside_the_names_of_another_crate_is_reached() -> Outcome {
    let found = way("shop/src/lib.rs", "min(one, 120)", "min(one, 121)")?;
    assert_eq!(found, is("least", "Command shop: main"));
    Ok(())
}

/// Break: join each `String::from` to it.
#[test]
fn a_conversion_reaches_who_asks_for_it() -> Outcome {
    let changed = reaches("shop/src/lib.rs", "\"60\"", "\"61\"")?.changed;
    let callers = changed.iter().flat_map(|one| &one.callers);
    let callers: Vec<&str> = callers.map(|caller| caller.step.name.as_str()).collect();
    assert_eq!(callers, ["turned"]);
    Ok(())
}

#[test]
fn a_call_on_a_generic_type_may_mean_each_one() -> Outcome {
    let found = way("lend/src/lib.rs", "        10\n", "        11\n")?;
    assert_eq!(
        found,
        is("u8::whole", "Command shop: Whole::whole? < sums < main")
    );
    Ok(())
}

/// What the change of a program's one file from `old` to `new` reaches.
fn rewritten(old: &str, new: &str) -> Outcome<Reaches> {
    let manifest =
        "[package]\nname = \"scale\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let program = Program::of(&[("Cargo.toml", manifest), ("src/main.rs", old)])?;
    let clone = program.clone.path();
    let base = clone.commit_all("the program").parse()?;
    program.write("src/main.rs", new)?;
    let index = program.indexed()?;
    let asked = Asked {
        clone,
        base,
        head: index.commit().clone(),
    };
    Ok(index.reaches(&asked, None, &System::default())?)
}

/// Breaks: tell that nobody calls what a trait declares, where who calls its implementation is known; or leave out one that
/// nobody calls either way.
#[test]
fn the_implementation_tells_who_calls_what_a_trait_declares() -> Outcome {
    let code = |kind: &str| {
        format!(
            "struct Cup;\n\ntrait Weighs {{\n    fn weigh(&self) -> {kind};\n    fn idle(&self) -> {kind};\n}}\n\n\
             impl Weighs for Cup {{\n    fn weigh(&self) -> {kind} {{\n        1\n    }}\n    \
             fn idle(&self) -> {kind} {{\n        2\n    }}\n}}\n\nfn main() {{\n    Cup.weigh();\n}}\n"
        )
    };
    let changed = rewritten(&code("u8"), &code("u16"))?.changed;
    let told: Vec<_> = changed
        .iter()
        .map(|one| (one.name.as_str(), one.ways.len()))
        .collect();
    assert_eq!(
        told,
        [("Weighs::idle", 0), ("Cup::weigh", 1), ("Cup::idle", 0)]
    );
    Ok(())
}

/// Break: leave the constants of patterns to the compiler, which puts their values there.
#[test]
fn a_constant_reaches_who_reads_it() -> Outcome {
    for (old, new, name) in [
        ("SIZE: u8 = 40", "SIZE: u8 = 43", "SIZE"),
        ("MOST: u8 = 41", "MOST: u8 = 43", "MOST"),
        ("LEAST: u8 = 210", "LEAST: u8 = 212", "LEAST"),
        ("LAST: u8 = 211", "LAST: u8 = 213", "LAST"),
        ("[u8; 1] = [42]", "[u8; 1] = [43]", "TABLE"),
    ] {
        let found = way("shop/src/lib.rs", old, new)?;
        let reads = if matches!(name, "LEAST" | "LAST") {
            "between"
        } else {
            "sizes"
        };
        assert_eq!(found, is(name, &format!("Command shop: {reads} < main")));
    }
    Ok(())
}

/// What a change of one name reaches.
trait CallersOf {
    /// The callers of the one changed name.
    fn callers(&self) -> Vec<&str>;
}

impl CallersOf for Reaches {
    fn callers(&self) -> Vec<&str> {
        let callers = self.changed.iter().flat_map(|one| &one.callers);
        callers.map(|caller| caller.step.name.as_str()).collect()
    }
}

/// Break: take a variable for the function that has its name.
#[test]
fn a_variable_calls_no_function() -> Outcome {
    let found = reaches("shop/src/lib.rs", "    240\n", "    241\n")?;
    assert_eq!(found.callers(), Vec::<&str>::new());
    assert_eq!(found.changed.len(), 1);
    Ok(())
}

/// Break: look for the modules of a file with a `path` below the module's name; or leave out one that is not there
/// without a word.
#[test]
fn a_module_stands_beside_the_file_that_a_path_names() -> Outcome {
    let found = reaches("shop/src/other/below.rs", "    250\n", "    251\n")?;
    assert_eq!(found.callers(), ["asks"]);
    assert_eq!(found.gaps, Vec::<String>::new());
    Ok(())
}

/// Breaks: tell of a constant in the body of a test as of code that serves, and that nobody calls it; go by the words of
/// one form of `cfg`; or pass over the `cfg` of what this build leaves out.
#[test]
fn what_stands_in_a_test_is_no_code_that_serves() -> Outcome {
    let changed = |above: &str| -> Outcome<usize> {
        let code = |lease: u8| {
            format!(
                "fn main() {{}}\n\n{above}\nmod tests {{\n    #[test]\n    fn it_ends() {{\n        const LEASE: u8 = \
                 {lease};\n        assert!(LEASE > 1);\n    }}\n\n    pub const MORE: u8 = {lease};\n}}\n"
            )
        };
        Ok(rewritten(&code(2), &code(3))?.changed.len())
    };
    for above in [
        "#[cfg(test)]",
        "#[cfg(all(target_pointer_width = \"64\", test))]",
        "#[cfg(any(test, target_pointer_width = \"16\"))]",
        "#[allow(unused)] #[cfg(test)]",
        "#[cfg(all(test, target_pointer_width = \"16\"))]",
        "#[cfg(any(all(test, windows), all(windows, test)))]",
    ] {
        assert_eq!(changed(above)?, 0, "{above}");
    }
    for above in ["", "#[cfg(any(test, target_pointer_width = \"64\"))]"] {
        assert_ne!(changed(above)?, 0, "{above}");
    }
    assert_ne!(changed("#[cfg(any(test, windows))]\n#[cfg(windows)]")?, 0);
    Ok(())
}

/// Breaks: pass what clippy warns of or a free function that belongs on a type, one that compares too; name no line of it; refuse one in a build
/// whose word is not asked; or take the answer of such a build for this one's.
#[test]
fn a_crate_is_refused_for_what_clippy_and_our_lint_find() -> Outcome {
    let manifest =
        "[package]\nname = \"scale\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let world = tempfile::tempdir()?;
    let checks = |code: &str, refuses: bool| -> Outcome<(bool, String)> {
        fs::create_dir_all(world.path().join("src"))?;
        fs::write(world.path().join("Cargo.toml"), manifest)?;
        fs::write(world.path().join("src/main.rs"), code)?;
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../clippy/check.sh");
        let mut check = Command::new("sh");
        check
            .args([script, "1.101.0", "--offline"])
            .current_dir(world.path())
            .env("CO_CLIPPY", &*crate::CLIPPY)
            .env("CARGO_TARGET_DIR", world.path().join("target"));
        if !refuses {
            check.env("CO_REFUSES", "");
        }
        let done = check.output()?;
        Ok((done.status.success(), String::from_utf8(done.stderr)?))
    };
    let good = "struct Cup;\nimpl Cup {\n    fn fill(&self) {}\n}\nfn main() {\n    Cup.fill();\n}\n";
    let free = "#[derive(PartialEq)] struct Cup;\nfn fill(_cup: &Cup) {}\nfn main() {\n    fill(&Cup);\n}\n";
    let warned =
        "fn main() {\n    let cups = 1;\n    println!(\"{}\", cups);\n    return;\n}\n";
    for (code, refuses, wants) in [
        (free, false, None),
        (
            free,
            true,
            Some(["fn fill belongs on Cup", "src/main.rs:2:4"]),
        ),
        (good, true, None),
        (warned, true, Some(["needless_return", "src/main.rs:4:5"])),
    ] {
        let (passes, told) = checks(code, refuses)?;
        assert_eq!(passes, wants.is_none(), "{told}");
        for part in wants.into_iter().flatten() {
            assert!(told.contains(part), "{told}");
        }
    }
    Ok(())
}

/// The system, as a program whose code is another one starts its builds.
struct Another;

impl CommandRunner for Another {
    fn run(&self, command: &co_core::Command) -> Result<Done, RunError> {
        let words = ["env", "CO_MAKER=another"].map(str::to_owned);
        let words = words.into_iter().chain(command.argv().iter().cloned());
        System::default().run(&command.clone().with_argv(words))
    }
}

/// The clippy of these tests, then `changes`, a command of the shell on `$facts`, each file of facts where it wrote its own.
/// It looks nowhere else: beside it other compilers make folders and take them away.
pub(crate) fn clippy_that(changes: &str, at: &Path) -> Outcome {
    let clippy = crate::CLIPPY.display();
    // The system's shell hands no search path of libraries on.
    let script = format!(
        "#!/bin/sh\nexport DYLD_LIBRARY_PATH=\"$SYSROOT/lib\"\n'{clippy}' \"$@\" || exit\n\
         while [ $# -gt 0 ] && [ \"$1\" != --out-dir ]; do shift; done\n\
         for facts in \"${{2-/nowhere}}\"/*.facts; do\n[ ! -f \"$facts\" ] || {changes}\ndone\n"
    );
    fs::write(at, script)?;
    Ok(fs::set_permissions(at, Permissions::from_mode(0o755))?)
}

/// Breaks: join what another program left of a crate that did not change since, when cargo has nothing to compile; or take
/// the facts of a clippy of other code.
#[test]
fn a_program_with_other_lints_reads_the_same_commit_anew() -> Outcome {
    let program = Program::new()?;
    let commit: Sha = program.clone.path().commit_all("the program").parse()?;
    let build = program.build();
    build.run(&commit, &System::default())?;
    let folder = tempfile::tempdir()?;
    let other = folder.path().join("other-clippy");
    clippy_that("sed -i.of-ours 's/\"maker\":\"/&0/' \"$facts\"", &other)?;
    let of_other = Build {
        clippy: &other,
        ..build
    };
    let left = of_other.run(&commit, &Another).map(drop);
    assert!(
        matches!(left, Err(CompileError::NoFacts(_))),
        "cargo left what stood there: {left:?}"
    );
    build.run(&commit, &System::default())?;
    Ok(())
}

/// The incremental folders of a program's build.
trait Taken {
    /// Their names.
    fn taken(&self) -> Outcome<BTreeSet<String>>;
}

impl Taken for Program {
    fn taken(&self) -> Outcome<BTreeSet<String>> {
        let folder = self.kept.path().join("target/debug/incremental");
        let names = fs::read_dir(folder)?
            .map(|one| Ok(one?.file_name().to_string_lossy().into_owned()));
        names.collect()
    }
}

/// Another version of this program, which stands at another path.
fn another_version(folder: &Path) -> Outcome<std::path::PathBuf> {
    let at = folder.join("co-callers");
    fs::copy(env!("CARGO_BIN_EXE_co-callers"), &at)?;
    Ok(at)
}

/// Breaks: leave what an earlier version built from; or remove the folder of a crate that did not change, or of a package
/// outside of the workspace, which the next build takes up.
#[test]
fn a_build_keeps_the_incremental_folders_of_the_next_alone() -> Outcome {
    let program = Program::new()?;
    let first: Sha = program.path().commit_all("the program").parse()?;
    let build = program.build();
    build.run(&first, &System::default())?;
    let before = program.taken()?;
    for of in ["lend-", "shop-", "plain-"] {
        assert!(before.iter().any(|name| name.starts_with(of)), "{before:?}");
    }
    build.run(&first, &System::default())?;
    assert_eq!(program.taken()?, before, "nothing changed");
    program.write("shop/tests/plain.rs", &format!("{TEST}\n"))?;
    let second: Sha = program.path().commit_all("a change").parse()?;
    build.run(&second, &System::default())?;
    assert_eq!(program.taken()?, before, "one crate changed");
    let folder = tempfile::tempdir()?;
    let other = another_version(folder.path())?;
    let of_other = Build {
        program: &other,
        ..build
    };
    of_other.run(&second, &System::default())?;
    let after = program.taken()?;
    let is_outside = |name: &&String| {
        ["axum-", "clap-", "clap_derive-"]
            .iter()
            .any(|of| name.starts_with(of))
    };
    let both: Vec<_> = before.intersection(&after).collect();
    assert_eq!(both.len(), 3, "{before:?}, then {after:?}");
    assert!(both.iter().all(is_outside), "{both:?}");
    assert_eq!(after.len(), before.len(), "{before:?}, then {after:?}");
    Ok(())
}

/// Breaks: keep what was compiled of a package at a commit that nothing names any more, or its checkout; remove either while another workspace names
/// it, be it one that does not compile; let one that does not compile, or that cargo cannot fetch now, keep what its lock file
/// does not name; leave the mark of a whole checkout on one that is removed in part; or have the next build compile again what
/// this one took.
#[test]
fn of_a_package_by_its_commit_the_named_ones_alone_stay() -> Outcome {
    let away = tempfile::tempdir()?;
    let laid = away.path();
    laid.init("main");
    let at = |version: u8| -> Outcome<String> {
        laid.put(
            "Cargo.toml",
            "[package]\nname = \"laid\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )?;
        let code = format!("pub fn lays() -> u8 {{\n    {version}\n}}\n");
        laid.put("src/lib.rs", &code)?;
        Ok(laid.commit_all("a version"))
    };
    let (first, second, third) = (at(1)?, at(2)?, at(3)?);
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
        ("src/lib.rs", ""),
    ])?;
    let url = format!("file://{}", laid.canonicalize()?.display());
    let names = |folder: &str, name: &str, rev: &str| -> Outcome {
        let package = format!("name = \"{name}\"\nversion = \"0.1.0\"\n");
        program.write(
            &format!("{folder}Cargo.toml"),
            &format!(
                "[package]\n{package}edition = \"2024\"\n[dependencies]\nlaid = {{ git = \"{url}\", rev = \"{rev}\" }}\n[workspace]\n"
            ),
        )?;
        program.write(
            &format!("{folder}Cargo.lock"),
            &format!(
                "version = 4\n\n[[package]]\nname = \"laid\"\nversion = \"0.1.0\"\nsource = \"git+{url}?rev={rev}#{rev}\"\n\n[[package]]\n{package}dependencies = [\n \"laid\",\n]\n"
            ),
        )
    };
    let builds = || -> Outcome<BTreeSet<String>> {
        let commit: Sha = program.path().commit_all("a commit").parse()?;
        // By its steps in a fence, so with a cargo home of its own.
        let build = Build {
            whose: Whose::Within(Bounds::default()),
            ..program.build()
        };
        build.run(&commit, &System::default())?;
        let parts = program.kept.path().join("target/debug/build/laid");
        let parts = fs::read_dir(parts)?
            .map(|one| Ok(one?.file_name().to_string_lossy().into_owned()));
        parts.collect()
    };
    // Cargo names each by the first letters of its commit.
    let holds = |revs: &[&str]| -> Outcome {
        let checkouts = program.kept.path().join("store/git/checkouts");
        let repository = fs::read_dir(checkouts)?.next().ok_or("a repository")??;
        let each = fs::read_dir(repository.path())?
            .map(|one| Ok(one?.file_name().to_string_lossy().into_owned()));
        let each: Vec<String> = each.collect::<Outcome<_>>()?;
        assert_eq!(each.len(), revs.len(), "{each:?}");
        let is_there = |rev: &&str| each.iter().any(|one| rev.starts_with(&**one));
        assert!(revs.iter().all(is_there), "{each:?} of {revs:?}");
        Ok(())
    };
    program.write("apart/src/lib.rs", "")?;
    names("", "top", &first)?;
    names("apart/", "under", &first)?;
    let of_first = builds()?;
    assert!(!of_first.is_empty());

    names("", "top", &second)?;
    let of_both = builds()?;
    assert!(of_both.is_superset(&of_first), "`apart` names the first");
    assert_eq!(of_both.len(), 2 * of_first.len());
    holds(&[&first, &second])?;

    names("apart/", "under", &second)?;
    program.write("src/lib.rs", "pub fn wrong() -> u8 {\n    \"1\"\n}\n")?;
    assert_eq!(builds()?, of_both, "the one that does not compile names it");
    holds(&[&second])?;

    program.write("src/lib.rs", "")?;
    let of_second = builds()?;
    assert!(of_second.is_disjoint(&of_first));
    assert_eq!(of_second.len(), of_first.len());
    holds(&[&second])?;

    let written = || -> Outcome<std::time::SystemTime> {
        let part = of_second.first().ok_or("a part")?;
        let part = program
            .kept
            .path()
            .join("target/debug/build/laid")
            .join(part);
        Ok(part
            .join("fingerprint/invoked.timestamp")
            .metadata()?
            .modified()?)
    };
    let before = written()?;
    program.write("README.md", "")?;
    assert_eq!(builds()?, of_second);
    assert_eq!(written()?, before, "it was compiled again");

    for folder in [("", "top"), ("apart/", "under")] {
        names(folder.0, folder.1, &third)?;
    }
    #[cfg(target_os = "macos")]
    {
        // Its removal is cut short at a file that the system lets nobody remove.
        let checkouts = program.kept.path().join("store/git/checkouts");
        let repository = fs::read_dir(checkouts)?.next().ok_or("a repository")??;
        let mut each = fs::read_dir(repository.path())?;
        let one = each.next().ok_or("the second's checkout")??.path();
        let locks = |flag: &str| {
            let file = one.join("src/lib.rs");
            Command::new("chflags").arg(flag).arg(file).status()
        };
        assert!(one.join(".cargo-ok").exists() && locks("uchg")?.success());
        builds()?;
        let is_whole = one.join(".cargo-ok").exists();
        assert!(one.join("src/lib.rs").exists() && locks("nouchg")?.success());
        assert!(!is_whole, "cargo would take what is left of it for whole");
        program.write("README.md", "more")?;
    }
    assert!(builds()?.is_disjoint(&of_second));
    holds(&[&third])?;

    // Of a repository that is not there cargo gets nothing, now.
    program.write("away/src/lib.rs", "")?;
    let gone = format!("file://{}", away.path().join("gone").display());
    let package = "name = \"away\"\nversion = \"0.1.0\"\n";
    program.write(
        "away/Cargo.toml",
        &format!(
            "[package]\n{package}edition = \"2024\"\n[dependencies]\nlost = {{ git = \"{gone}\", rev = \"{third}\" }}\n[workspace]\n"
        ),
    )?;
    program.write(
        "away/Cargo.lock",
        &format!(
            "version = 4\n\n[[package]]\n{package}dependencies = [\n \"lost\",\n]\n\n[[package]]\nname = \"lost\"\nversion = \"0.1.0\"\nsource = \"git+{gone}?rev={third}#{third}\"\n"
        ),
    )?;
    for folder in [("", "top"), ("apart/", "under")] {
        names(folder.0, folder.1, &second)?;
    }
    assert_eq!(builds()?.len(), of_second.len(), "`away` names no `laid`");
    holds(&[&second, &third])?;
    for folder in [("", "top"), ("apart/", "under")] {
        names(folder.0, folder.1, &first)?;
    }
    builds()?;
    holds(&[&first, &third])
}

/// Breaks: remove an incremental folder after a build that lacks a crate or the tests of one.
#[test]
fn a_build_that_lacks_a_part_leaves_each_incremental_folder() -> Outcome {
    const WRONG: &str = "pub fn wrong() -> u8 {\n    \"1\"\n}\n";
    let folder = tempfile::tempdir()?;
    let other = another_version(folder.path())?;
    for file in ["shop/src/lib.rs", "shop/tests/plain.rs"] {
        let program = Program::new()?;
        let commit: Sha = program.path().commit_all("the program").parse()?;
        let build = program.build();
        build.run(&commit, &System::default())?;
        let before = program.taken()?;
        program.write(file, WRONG)?;
        let commit: Sha = program.path().commit_all("a fault").parse()?;
        let of_other = Build {
            program: &other,
            ..build
        };
        of_other.run(&commit, &System::default())?;
        let after = program.taken()?;
        assert!(after.is_superset(&before), "{file}");
        assert!(after.len() > before.len(), "{file}: the build began");
    }
    Ok(())
}

/// Breaks: remove the incremental folders of a workspace that did not compile, which its next commit may mend; or have one that
/// cargo itself refuses keep those of the others for good; or remove any where another machine gave no answer.
#[test]
fn a_workspace_that_is_not_read_keeps_its_own_incremental_folders_alone() -> Outcome {
    const LACKS: &str = "[dependencies]\nlacking = { path = \"lacking\" }\n";
    const AWAY: &str = "[dependencies]\naway = { git = \"https://127.0.0.1:1/away\" }\n";
    let manifest = |more: &str| {
        format!(
            "[package]\nname = \"apart\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n{more}"
        )
    };
    let folder = tempfile::tempdir()?;
    let other = another_version(folder.path())?;
    for (file, fault, own, others) in [
        (
            "apart/src/lib.rs",
            "pub fn wrong() -> u8 {\n    \"1\"\n}\n",
            true,
            false,
        ),
        ("apart/Cargo.toml", &manifest(LACKS), false, false),
        ("apart/Cargo.toml", &manifest(AWAY), true, true),
    ] {
        let program = Program::new()?;
        program.write("apart/Cargo.toml", &manifest(""))?;
        program.write(
            "apart/Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"apart\"\nversion = \"0.1.0\"\n",
        )?;
        program.write("apart/src/lib.rs", "pub fn right() {}\n")?;
        let commit: Sha = program.path().commit_all("the program").parse()?;
        let build = program.build();
        build.run(&commit, &System::default())?;
        let before = program.taken()?;
        program.write(file, fault)?;
        let commit: Sha = program.path().commit_all("a fault").parse()?;
        let of_other = Build {
            program: &other,
            ..build
        };
        of_other.run(&commit, &System::default())?;
        let after = program.taken()?;
        let of = |name: &str| -> Vec<&String> {
            before.iter().filter(|one| one.starts_with(name)).collect()
        };
        let (apart, shop) = (of("apart-"), of("shop-"));
        assert!(!apart.is_empty() && !shop.is_empty(), "{before:?}");
        for (folders, stay) in [(apart, own), (shop, others)] {
            let stays = |one: &&String| after.contains(*one) == stay;
            assert!(folders.iter().all(stays), "{fault}: {after:?}");
        }
    }
    Ok(())
}

/// Break: remove the incremental folders where cargo itself refuses the only workspace.
#[test]
fn a_commit_of_which_nothing_is_read_keeps_each_incremental_folder() -> Outcome {
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
        ("src/lib.rs", "pub fn right() {}\n"),
    ])?;
    let commit: Sha = program.path().commit_all("the program").parse()?;
    program.build().run(&commit, &System::default())?;
    let before = program.taken()?;
    assert!(!before.is_empty());
    program.write("Cargo.toml", "[package]\nname = \"top\"\nedition = \"1\"\n")?;
    let commit: Sha = program.path().commit_all("a fault").parse()?;
    program.lacks(&commit)?;
    assert_eq!(program.taken()?, before);
    Ok(())
}

/// Break: remove the incremental folders of a crate whose facts name none.
#[test]
fn a_crate_that_names_no_incremental_folder_keeps_each() -> Outcome {
    let program = Program::new()?;
    let commit: Sha = program.path().commit_all("the program").parse()?;
    let build = program.build();
    build.run(&commit, &System::default())?;
    let before = program.taken()?;
    let folder = tempfile::tempdir()?;
    let other = another_version(folder.path())?;
    let silent = folder.path().join("silent-clippy");
    clippy_that(
        "sed -i.of-ours 's/\"incremental\":\"[^\"]*\"/\"incremental\":null/' \"$facts\"",
        &silent,
    )?;
    let of_other = Build {
        program: &other,
        clippy: &silent,
        ..build
    };
    of_other.run(&commit, &System::default())?;
    let after = program.taken()?;
    assert!(after.is_superset(&before), "{before:?}, then {after:?}");
    assert!(after.len() > before.len(), "the build began");
    Ok(())
}

/// Break: remove folders behind a link that the compiled code laid.
#[test]
fn a_build_removes_no_incremental_folder_behind_a_link() -> Outcome {
    let program = Program::new()?;
    let commit: Sha = program.path().commit_all("the program").parse()?;
    let elsewhere = tempfile::tempdir()?;
    let own = elsewhere.path().join("own-1");
    fs::create_dir(&own)?;
    let built = program.kept.path().join("target/debug");
    fs::create_dir_all(&built)?;
    symlink(elsewhere.path(), built.join("incremental"))?;
    program.build().run(&commit, &System::default())?;
    assert!(program.taken()?.len() > 1, "the build wrote there");
    assert!(own.exists());
    Ok(())
}

/// Break: leave any of the locks that git left in the checkout when the build before was cut.
#[test]
fn a_build_goes_on_where_one_was_cut_while_git_wrote() -> Outcome {
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[package]\nname = \"one\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
        ("src/lib.rs", "pub fn one() -> u8 {\n    1\n}\n"),
    ])?;
    program.indexed()?;
    for lock in ["config.lock", "index.lock", "HEAD.lock"] {
        fs::write(program.kept.path().join("checkout/.git").join(lock), "")?;
        program.write("src/lib.rs", &format!("//! {lock}\n"))?;
        let commit = program.clone.path().commit_all(lock).parse()?;
        assert_eq!(*program.index_of(&commit)?.commit(), commit, "{lock}");
    }
    Ok(())
}

/// The library that the program of [`with_cups`] asks for, by the commits of its two versions.
struct Cups {
    folder: TempDir,
    commits: Vec<Sha>,
}

impl Cups {
    const ADDRESS: &str = "https://github.com/acme/cups";

    fn new() -> Outcome<Cups> {
        let folder = tempfile::tempdir()?;
        folder.path().init("main");
        folder
            .path()
            .run(&["config", "uploadpack.allowAnySHA1InWant", "true"]);
        folder.path().put(
            "Cargo.toml",
            "[package]\nname = \"cups\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )?;
        let mut commits = Vec::new();
        for name in ["fills", "empties"] {
            let text = format!("pub fn {name}() {{}}\n");
            folder.path().put("src/lib.rs", &text)?;
            commits.push(folder.path().commit_all(name).parse()?);
        }
        Ok(Cups { folder, commits })
    }

    /// The machine that finds it on GitHub.
    fn served(&self) -> Machine {
        Machine::serving(Cups::ADDRESS, self.folder.path())
    }
}

/// A program that asks for the library in `lib/cups`.
fn with_cups() -> Outcome<Program> {
    let manifest = "[workspace]\n[package]\nname = \"one\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let program = Program::of(&[("Cargo.toml", manifest), ("src/lib.rs", "")])?;
    let asks = format!("{manifest}[dependencies]\ncups = {{ path = \"lib/cups\" }}\n");
    program.write("Cargo.toml", &asks)?;
    program.write(
        "Cargo.lock",
        "version = 4\n\n[[package]]\nname = \"cups\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"one\"\nversion = \"0.1.0\"\ndependencies = [\n \"cups\",\n]\n",
    )?;
    Ok(program)
}

const FILLS: &str = "pub fn one() {\n    cups::fills();\n}\n";

/// Breaks: leave a submodule out; keep the files of one that the commit names no more; keep one at the commit before; fetch
/// again what is there; or take away what lies outside of the files.
#[test]
fn a_submodule_is_built_at_the_commit_that_is_named() -> Outcome {
    let (cups, program) = (Cups::new()?, with_cups()?);
    let built = |text: &str, commit: Option<usize>, on: &Machine| -> Outcome<_> {
        program.write("src/lib.rs", text)?;
        let named = commit.map(|commit| cups.commits[commit].as_str());
        let named = named.map(|commit| ("lib/cups".to_owned(), Cups::ADDRESS, commit));
        let commit = program.path().commit_with(named.as_slice());
        let told = match program.told_of(&commit, on) {
            Err(error) => return Ok(Err(error.to_string())),
            Ok(told) => told,
        };
        // The submodule is a crate of the same workspace, so it is read where the one that names it is not.
        Ok(match told.contains("was not read") {
            true => Err(told),
            false => Ok(()),
        })
    };
    let (served, nowhere) = (cups.served(), Machine::default());
    let empties = "pub fn one() {\n    cups::empties();\n}\n";
    assert_eq!(built(FILLS, Some(0), &served)?, Ok(()));
    assert_eq!(built(empties, Some(1), &served)?, Ok(()));
    // Both are there now, so nothing is asked of GitHub.
    let part = built(FILLS, Some(1), &nowhere)?.expect_err("it has that name no more");
    assert!(part.contains("error[E0425]"), "{part}");
    assert!(
        built(empties, None, &nowhere)?.is_err(),
        "nothing of it stays"
    );
    // Whatever stands in the list, nothing goes but below the files.
    let outside = program.kept.path().join("outside");
    let own = program.kept.path().join("checkout/.git/own");
    fs::create_dir(&outside)?;
    fs::create_dir(&own)?;
    let list = [
        "../outside",
        &outside.display().to_string(),
        "lib/../../outside",
        ".git/own",
        ".GIT/own",
        "",
    ];
    let laid = program.kept.path().join("checkout/.git/submodules-laid");
    fs::write(laid, list.join("\n"))?;
    assert_eq!(built(FILLS, Some(0), &nowhere)?, Ok(()));
    assert!(outside.exists() && own.exists());
    Ok(())
}

/// Breaks: build without what gave no answer now; tell it as the fault of the commit; or hide that a
/// submodule was missing.
#[test]
fn a_build_tells_which_submodule_it_lacked() -> Outcome {
    let (cups, program) = (Cups::new()?, with_cups()?);
    program.write("src/lib.rs", FILLS)?;
    let commit = |address: &str| {
        let named = ("lib/cups".to_owned(), address, cups.commits[0].as_str());
        program.path().commit_with(&[named])
    };
    let lacks = |address: &str| -> Outcome<String> {
        let (commit, machine) = (commit(address), Machine::default());
        let compiled = program.build().run(&commit, &machine)?;
        Index::of_compiled(program.path(), commit, &compiled, &machine)?.lacks()
    };
    let why = lacks(Cups::ADDRESS)?;
    assert!(
        why.contains("the submodule `lib/cups`: https://github.com/acme/cups does not give it to everybody"),
        "{why}"
    );
    let away = "fatal: unable to access: Could not resolve host: github.com";
    let commit = commit("https://github.com/acme/cups.git");
    let made = program.build().run(&commit, &Machine::saying(away));
    let away = made.map(drop).expect_err("the library is not there");
    assert!(
        matches!(away, CompileError::Submodules(NoPart::NoNetwork(_))),
        "{away}"
    );
    assert!(!away.lies_in_commit());
    for address in [
        "https://github.com.evil/acme/cups",
        "ext::sh -c whoami",
        "../cups",
    ] {
        let why = lacks(address)?;
        assert!(why.contains("its address is none"), "{address}: {why}");
    }
    Ok(())
}

/// Breaks: hold the names of the submodules however long they are; or try such a commit again.
#[test]
fn a_build_of_submodules_with_too_many_names_is_not_tried_again() -> Outcome {
    let (cups, program) = (Cups::new()?, with_cups()?);
    program.write("src/lib.rs", FILLS)?;
    let long = format!("{}{}", Cups::ADDRESS, "/".repeat(16 << 20));
    let named = (
        "lib/cups".to_owned(),
        long.as_str(),
        cups.commits[0].as_str(),
    );
    let commit = program.path().commit_with(&[named]);
    let refused = program.build().run(&commit, &cups.served()).map(drop);
    let refused = refused.expect_err("it reads no such list");
    let why = "the names of its libraries take more than 16 MB";
    assert_eq!(refused.sentence(), why);
    assert!(refused.lies_in_commit());
    Ok(())
}

/// Break: fetch and lay each submodule that a commit names, however many they are.
#[test]
fn the_submodules_past_the_most_are_told_as_missing() -> Outcome {
    let cups = Cups::new()?;
    let manifest = "[package]\nname = \"one\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let program = Program::of(&[("Cargo.toml", manifest), ("src/lib.rs", "")])?;
    program.write("src/lib.rs", "pub fn one() {\n    missing();\n}\n")?;
    let named: Vec<_> = (10..59)
        .map(|nth| {
            let path = format!("lib/cups{nth}");
            (path, Cups::ADDRESS, cups.commits[0].as_str())
        })
        .collect();
    let commit = program.path().commit_with(&named);
    let why = program.told_of(&commit, &cups.served())?;
    assert!(why.contains("`lib/cups58`: it is one of too many"), "{why}");
    assert!(!why.contains("cups57"), "{why}");
    Ok(())
}

/// Commits what `folder` holds with 1,100 files of 1 MB beside it, which git keeps once: more than half of what may be laid.
fn with_many(folder: &Path) -> Outcome<Sha> {
    let large = tempfile::NamedTempFile::new()?;
    fs::write(&large, "/".repeat(1 << 20))?;
    let large = folder.run(&["hash-object", "-w", &large.path().to_string_lossy()]);
    let named = (0..1_100).map(|nth| format!("100644,{large},many/{nth}"));
    let named: Vec<String> = named.collect();
    let named = named.iter().flat_map(|one| ["--cacheinfo", one]);
    let add: Vec<&str> = ["update-index", "--add"].into_iter().chain(named).collect();
    folder.run(&add);
    folder.run(&["commit", "-q", "-m", "many files"]);
    Ok(folder.head().parse()?)
}

/// Breaks: measure each submodule by itself; leave out what the commit itself takes; or measure after files are written.
#[test]
fn a_commit_and_its_submodules_have_one_bound_on_the_disk() -> Outcome {
    let (cups, program) = (Cups::new()?, with_cups()?);
    program.write("src/lib.rs", FILLS)?;
    let many = with_many(cups.folder.path())?;
    let refused = |commit: &Sha| {
        let made = program.build().run(commit, &cups.served()).map(drop);
        made.expect_err("they take too much together")
    };
    let named = ["lib/cups", "lib/more"]
        .map(|path| (path.to_owned(), Cups::ADDRESS, many.as_str()));
    let two = program.path().commit_with(&named);
    program.path().run(&["rm", "-q", "--cached", "lib/more"]);
    program.path().commit_with(&named[..1]);
    let one = with_many(program.path())?;
    for (commit, which) in [(two, "two submodules"), (one, "the commit and one")] {
        let refused = refused(&commit);
        let why = "the files of the commit take more than 2048 MB";
        assert_eq!(refused.sentence(), why, "{which}");
        assert!(refused.lies_in_commit(), "{which}");
        assert!(!program.kept.path().join("checkout").exists(), "{which}");
    }
    Ok(())
}

/// Break: read facts of any size.
#[test]
fn facts_beyond_what_a_program_may_read_end_the_build() -> Outcome {
    let program = Program::new()?;
    let commit: Sha = program.clone.path().commit_all("the program").parse()?;
    let folder = tempfile::tempdir()?;
    let large = folder.path().join("large-clippy");
    clippy_that(
        "dd if=/dev/null of=\"$facts\" bs=1 seek=3000000 count=0",
        &large,
    )?;
    let read_by = ReadBy {
        limits: Limits {
            facts_mb: 2,
            ..Limits::USUAL
        },
        ..ReadBy::default()
    };
    let build = Build {
        clippy: &large,
        read_by: &read_by,
        ..program.build()
    };
    let refused = build.run(&commit, &System::default()).map(drop);
    let refused = refused.expect_err("it reads no such file");
    assert!(matches!(refused, CompileError::TooMuch(_)), "{refused:?}");
    assert!(refused.lies_in_commit(), "another try reads as much");
    Ok(())
}

/// Break: keep the whole of a long constant.
#[test]
fn a_constant_longer_than_all_facts_may_be_ends_no_build() -> Outcome {
    let many = 250_000;
    let numbers = "4096, ".repeat(many);
    let table = format!("pub const TABLE: [u16; {many}] = [{numbers}];\n");
    let program = Program::of(&[
        (
            "Cargo.toml",
            &crate::lints::MANIFEST.replace("NAME", "kiln"),
        ),
        ("src/lib.rs", &table),
    ])?;
    let commit: Sha = program.clone.path().commit_all("the program").parse()?;
    let read_by = ReadBy {
        limits: Limits {
            facts_mb: 1,
            ..Limits::USUAL
        },
        ..ReadBy::default()
    };
    let build = Build {
        read_by: &read_by,
        ..program.build()
    };
    build.run(&commit, &System::default())?;
    Ok(())
}

/// Breaks: try a build again that took more than the fence lets it, or give up one that ran out of time.
#[test]
fn a_build_past_a_bound_of_the_fence_lies_in_the_commit_and_one_past_its_time_does_not() {
    let past = || RunError::PastBound("it took more memory".to_owned());
    let slow = || RunError::Timeout {
        program: "cargo".to_owned(),
        deadline: Duration::from_secs(1),
    };
    let cases: [(&dyn Fn() -> RunError, bool); 2] = [(&past, true), (&slow, false)];
    for (ended, lies) in cases {
        let nothing = CompileError::from(NoWorkspace::Run(ended()));
        for refused in [CompileError::from(ended()), nothing] {
            assert_eq!(refused.lies_in_commit(), lies, "{refused:?}");
        }
        let part = NoPart::from(ended());
        assert_eq!(matches!(part, NoPart::InCommit(_)), lies, "{part:?}");
    }
}

/// Breaks: move co to another compiler without the folder of its clippy, or without the one that reads the projects.
#[test]
fn co_names_the_compiler_that_serves_and_holds_its_clippy() -> Outcome {
    let co = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let named = Compiler::named_in(&fs::read_to_string(co.join("rust-toolchain.toml"))?)?;
    assert_eq!(named, Compiler::SERVES);
    let clippy = co.join("clippy").join(named.version()).join("Cargo.toml");
    assert!(clippy.is_file(), "{}", clippy.display());
    Ok(())
}

/// Break: say that nobody calls it.
#[test]
fn code_for_another_system_is_told_as_not_compiled() -> Outcome {
    let off = |old: &str, new: &str| -> Outcome<Vec<bool>> {
        let changed = reaches("shop/src/lib.rs", old, new)?.changed;
        Ok(changed.iter().map(|one| one.off).collect())
    };
    assert_eq!(off("    100\n", "    101\n")?, [true]);
    assert_eq!(off("    80\n", "    81\n")?, [false]);
    Ok(())
}

/// Break: take another compiler. Read how it writes each kind of call, then name it in `Compiler`.
#[test]
fn nothing_is_missing_from_the_index_of_a_program_that_compiles() -> Outcome {
    let gaps = reaches("shop/src/lib.rs", "    80\n", "    81\n")?.gaps;
    assert_eq!(gaps, Vec::<String>::new());
    Ok(())
}

/// Break: end at the first error, or tell nothing of what is left out.
#[test]
fn tests_that_do_not_compile_are_told_as_missing() -> Outcome {
    let program = Program::new()?;
    program.write(
        "shop/tests/plain.rs",
        "#[test]\nfn broken() {\n    let _: u8 = \"\";\n}\n",
    )?;
    let index = String::from_utf8(program.indexed()?.written()?)?;
    assert!(
        index.contains("The tests of `shop/tests/plain.rs` were not read: error[E0308]: mismatched types, at shop/tests/plain.rs:3:"),
        "{index}"
    );
    assert!(!index.contains("None of the tests"), "{index}");
    Ok(())
}

/// Breaks: throw away the crates of a workspace that compile, since another one of it does not; name no crate that is
/// missing; or name one that was read.
#[test]
fn a_crate_that_does_not_compile_leaves_the_others_of_its_workspace() -> Outcome {
    let program = Program::new()?;
    program.write("shop/src/lib.rs", "fn broken() {\n    missing();\n}\n")?;
    let index = String::from_utf8(program.indexed()?.written()?)?;
    assert!(index.contains(r#""file":"lend/src/lib.rs""#), "{index}");
    assert!(
        index.contains("The code below `shop` was not read: error[E0425]"),
        "{index}"
    );
    assert!(!index.contains("The code below `lend`"), "{index}");
    Ok(())
}

/// Breaks: tell the same reason once for each crate that needs the broken one; or name the package at the top by nothing.
#[test]
fn many_crates_missing_for_one_reason_are_told_in_one_line() -> Outcome {
    let program = Program::new()?;
    let names = ["a", "b", "c", "d"];
    for name in names {
        let manifest = format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nlend = {{ path = \"../lend\" }}\n"
        );
        program.write(&format!("{name}/Cargo.toml"), &manifest)?;
        program.write(&format!("{name}/src/lib.rs"), "")?;
    }
    program.write(
        "Cargo.toml",
        "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nlend = { path = \"lend\" }\n[workspace]\nmembers = [\"a\", \"b\", \"c\", \"d\", \"lend\", \"whole\"]\nexclude = [\"axum\", \"clap\", \"clap_derive\", \"shop\"]\nresolver = \"3\"\n",
    )?;
    program.write("src/lib.rs", "")?;
    program.write(
        "whole/Cargo.toml",
        "[package]\nname = \"whole\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )?;
    program.write("whole/src/lib.rs", "pub fn stands() {}\n")?;
    program.write("lend/src/lib.rs", "fn broken() {\n    missing();\n}\n")?;
    program.lock()?;
    let index = String::from_utf8(program.indexed()?.written()?)?;
    let line = r#""gaps":["No code of the top folder, `a`, `b` and 3 more was read: error[E0425]"#;
    assert!(index.contains(line), "{index}");
    assert!(
        index.contains(r#"at lend/src/lib.rs:2:5."],"unread""#),
        "{index}"
    );
    // Each stands by itself for whoever compares two commits.
    assert!(index.contains("The code below `d` was not read"), "{index}");
    Ok(())
}

/// Breaks: read no example or bench; let one that does not compile, or that waits for a feature, take another with it or go
/// without a word; take its call for one that keeps code in use; or pick every test for it.
#[test]
fn examples_and_benches_are_read_as_tests_are() -> Outcome {
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n\n[features]\nmore = []\n\n[[example]]\nname = \"late\"\nrequired-features = [\"more\"]\n",
        ),
        ("src/lib.rs", "mod inner;\n\npub fn opens() {}\n"),
        ("src/inner.rs", "pub fn shown() {}\n"),
        (
            "examples/shows.rs",
            "struct Cup;\n\nfn main() {\n    top::opens();\n    fill(&Cup);\n}\n\nfn fill(_cup: &Cup) {}\n",
        ),
        ("examples/broken.rs", "fn main() {\n    missing();\n}\n"),
        ("examples/late.rs", "fn main() {}\n"),
        ("benches/times.rs", "fn main() {\n    top::opens();\n}\n"),
        (
            "benches/night.rs",
            "#![feature(test)]\n\nextern crate test;\n\nfn main() {}\n",
        ),
    ])?;
    let index = String::from_utf8(program.indexed()?.written()?)?;
    for told in [
        r#""files":["benches/times.rs","examples/shows.rs","src/inner.rs","src/lib.rs"]"#,
        "`examples/broken.rs` was not read: error[E0425]",
        "`benches/night.rs` was not read: error[E0554]",
        "`examples/late.rs` was not read: cargo compiles it only with `more`.",
        r#""name":"fill","at":{"file":"examples/shows.rs""#,
        r#""lacks":[]"#,
    ] {
        assert!(index.contains(told), "{told}: {index}");
    }
    let find = r#""finds":[{"file":"examples/shows.rs","line":8,"lint":"free-function""#;
    assert!(index.contains(find), "{index}");
    Ok(())
}

/// Break: call a whole package missing for one program of it.
#[test]
fn a_program_that_does_not_compile_leaves_its_library() -> Outcome {
    let program = Program::new()?;
    program.write("shop/src/bin/late.rs", "fn main() {\n    missing();\n}\n")?;
    let index = String::from_utf8(program.indexed()?.written()?)?;
    assert!(index.contains(r#""file":"shop/src/lib.rs""#), "{index}");
    assert!(
        index.contains("The code of `shop/src/bin/late.rs` was not read: error[E0425]"),
        "{index}"
    );
    Ok(())
}

/// Breaks: take a list for the crate's own that an earlier commit left; or have git write each file anew.
#[test]
fn the_next_commit_compiles_what_it_reaches() -> Outcome {
    let program = Program::new()?;
    program.indexed()?;
    // A new clone has other times, which count for nothing.
    let fresh = std::time::SystemTime::now() + Duration::from_secs(5);
    for (file, _) in FILES {
        let path = program.clone.path().join(file);
        fs::File::options()
            .write(true)
            .open(path)?
            .set_modified(fresh)?;
    }
    let times = || -> Outcome<Vec<(String, std::time::SystemTime)>> {
        let mut times = Vec::new();
        for file in program.facts()? {
            let name = file.file_name().unwrap_or_default();
            times.push((
                name.to_string_lossy().into_owned(),
                file.metadata()?.modified()?,
            ));
        }
        times.sort();
        Ok(times)
    };
    // A cache gives the folder back as a copy: the files' times are the same, and to git each looks changed.
    let (kept, away) = (
        program.kept.path(),
        program.clone.path().with_extension("away"),
    );
    fs::rename(kept, &away)?;
    let copied = Command::new("cp")
        .arg("-Rp")
        .args([&*away, kept])
        .status()?;
    assert!(copied.success());
    fs::remove_dir_all(&away)?;
    let before = times()?;
    program.write("shop/src/lib.rs", &SHOP.replace("    80\n", "    81\n"))?;
    program.indexed()?;
    let after = times()?;
    assert_eq!(before.len(), after.len());
    let anew = before
        .iter()
        .zip(&after)
        .filter(|(before, after)| before != after);
    let anew: Vec<&str> = anew
        .map(|((name, _), _)| name.split('-').next().unwrap_or(name))
        .collect();
    assert!(
        anew.contains(&"shop") && !anew.contains(&"lend"),
        "{anew:?}"
    );
    Ok(())
}

/// Breaks: compile the files as they lie in the clone; or set the times of its files, by which its own build goes.
#[test]
fn the_clone_stays_as_it_is_and_its_edits_out_of_the_index() -> Outcome {
    let program = Program::new()?;
    let commit = program.clone.path().commit_all("the program");
    program.write(
        "shop/src/main.rs",
        "fn main() {\n    shop::plain();\n    broken(\n",
    )?;
    let times = || -> Outcome<Vec<std::time::SystemTime>> {
        let path = |(file, _): &(&str, &str)| program.clone.path().join(file);
        let times = FILES
            .iter()
            .map(|file| fs::metadata(path(file))?.modified());
        Ok(times.collect::<Result<_, _>>()?)
    };
    let before = times()?;
    let made = program.compile(&commit)?;
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let own = Index::read(INDEX.as_slice())?.commit().to_string();
    let without_edit = String::from_utf8(INDEX.clone())?.replace(&own, &commit);
    assert_eq!(fs::read_to_string(program.index())?, without_edit);
    assert_eq!(times()?, before);
    assert!(!program.clone.path().join("target").exists());
    Ok(())
}

/// Break: ask cargo for the libraries of a repository that has none.
#[test]
fn programs_without_a_library_have_their_tests_read() -> Outcome {
    let program = Program::new()?;
    program.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"solo\"]\nresolver = \"3\"\n",
    )?;
    program.write(
        "solo/Cargo.toml",
        "[package]\nname = \"solo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )?;
    program.write(
        "solo/src/main.rs",
        "fn main() {\n    plain();\n}\n\nfn plain() {}\n\n#[test]\nfn a_test() {\n    plain();\n}\n",
    )?;
    program.lock()?;
    let index = String::from_utf8(program.indexed()?.written()?)?;
    assert!(index.contains("\"gaps\":[]"), "{index}");
    Ok(())
}

/// Break: tell each function that a build script writes by itself; or take those of a module for a part of the function
/// that has its name.
#[test]
fn written_code_is_told_as_missing_in_one_sentence() -> Outcome {
    let program = Program::new()?;
    program.write(
        "shop/build.rs",
        "fn main() {
    let made = |n| format!(\"pub fn made_{n}() {{ crate::plain(); }}\\n\");
    let to = std::path::PathBuf::from(std::env::var(\"OUT_DIR\").unwrap());
    std::fs::write(to.join(\"made.rs\"), (0..5).map(made).collect::<String>()).unwrap();
    std::fs::write(to.join(\"inner.rs\"), \"{ const INNER: () = { let _ = &crate::SIZE; }; INNER }\").unwrap();
}
",
    )?;
    // What is written into a method is the method's, also where a module has its name.
    let made = "pub mod made {
    include!(concat!(env!(\"OUT_DIR\"), \"/made.rs\"));
}
pub struct Pot;
impl Pot {
    pub fn made(&self) {
        include!(concat!(env!(\"OUT_DIR\"), \"/inner.rs\"))
    }
}
";
    program.write("shop/src/lib.rs", &format!("{SHOP}\n{made}"))?;
    let index = program.indexed()?;
    let asked = Asked {
        clone: program.path(),
        base: index.commit().clone(),
        head: index.commit().clone(),
    };
    let gaps = index.reaches(&asked, None, &System::default())?.gaps;
    let gap = "The calls of what a build script writes are missing, such as those of `shop::made::made_0`.";
    assert_eq!(gaps, [gap]);
    Ok(())
}

/// Breaks: expect a list of each crate that lies in the repository; tell of a crate that the change leaves alone; or tell
/// nothing of one that no other uses, of a new file in one, or of lines that go; tell of a comment; or name the package
/// around the one that holds the file.
#[test]
fn a_crate_outside_the_workspace_is_told_as_missing_to_a_change_in_it() -> Outcome {
    let program = Program::new()?;
    program.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"shop\"]\nexclude = [\"lend\", \"alone\"]\nresolver = \"3\"\n",
    )?;
    program.write("alone/src/lib.rs", "pub fn alone() {\n    drop(1);\n}\n")?;
    let package = |name: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n")
    };
    let lend = format!(
        "{}[dependencies]\nspoon = {{ path = \"spoon\" }}\n",
        package("lend")
    );
    program.write("lend/Cargo.toml", &lend)?;
    program.write("lend/spoon/Cargo.toml", &package("spoon"))?;
    program.write(
        "lend/spoon/src/lib.rs",
        "pub fn stir() {\n    drop(1);\n}\n",
    )?;
    program.lock()?;
    let base = program.clone.path().commit_all("the program");
    let gaps = |file: &str, text: &str| -> Outcome<Vec<String>> {
        let before = fs::read_to_string(program.clone.path().join(file)).ok();
        program.write(file, text)?;
        let index = program.indexed()?;
        let asked = Asked {
            clone: program.clone.path(),
            base: base.parse()?,
            head: index.commit().clone(),
        };
        let gaps = index.reaches(&asked, None, &System::default())?.gaps;
        match before {
            Some(text) => program.write(file, &text)?,
            None => fs::remove_file(program.clone.path().join(file))?,
        }
        Ok(gaps)
    };
    let outside = ["The code of `lend` was not read: it is no member of the workspace."];
    let inner = INNER.replace("self.0 + 20", "self.0 + 21");
    assert_eq!(gaps("lend/src/inner.rs", &inner)?, outside);
    assert_eq!(gaps("lend/src/new.rs", "pub fn new() {}\n")?, outside);
    assert_eq!(
        gaps(
            "lend/spoon/src/lib.rs",
            "pub fn stir() {\n    drop(2);\n}\n"
        )?,
        ["The code of `spoon` was not read: it is no member of the workspace."]
    );
    assert_eq!(
        gaps("lend/spoon/src/lib.rs", "pub fn stir() {}\n")?,
        ["The code of `spoon` was not read: it is no member of the workspace."],
        "a line that goes"
    );
    let comment = format!("{INNER}// A word.\n");
    assert_eq!(gaps("lend/src/inner.rs", &comment)?, Vec::<String>::new());
    assert_eq!(
        gaps("alone/src/lib.rs", "pub fn alone() {\n    drop(2);\n}\n")?,
        [
            "The code of `alone/src/lib.rs` was not read: it is in no crate that was compiled."
        ]
    );
    let shop = SHOP.replace("drop(90)", "drop(91)");
    assert_eq!(gaps("shop/src/lib.rs", &shop)?, Vec::<String>::new());
    assert_eq!(
        gaps("shop/src/new.rs", "pub fn new() {}\n")?,
        [
            "The code of `shop/src/new.rs` was not read: it is in no crate that was compiled."
        ],
        "no module names it"
    );
    // A file that goes is no gap, though nothing of it was read.
    program.write("lend/src/inner.rs", INNER)?;
    program.write("shop/src/lib.rs", &format!("{SHOP}\nmod spare;\n"))?;
    program.write("shop/src/spare.rs", "pub fn spare() {\n    drop(1);\n}\n")?;
    let base = program.clone.path().commit_all("another change");
    program.write("shop/src/lib.rs", SHOP)?;
    fs::remove_file(program.clone.path().join("shop/src/spare.rs"))?;
    let index = program.indexed()?;
    let asked = Asked {
        clone: program.clone.path(),
        base: base.parse()?,
        head: index.commit().clone(),
    };
    let gaps = index.reaches(&asked, None, &System::default())?.gaps;
    assert_eq!(gaps, Vec::<String>::new());
    Ok(())
}

/// Breaks: read the top's workspace alone; name a program by its package or its file; give no index where one below it does not compile; or tell nothing of that one.
#[test]
fn each_workspace_of_a_repository_is_read_wherever_it_lies() -> Outcome {
    let program = Program::new()?;
    let alone = |name: &str| {
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n"
        )
    };
    for (folder, code) in [
        (
            "onchain/tool",
            "fn main() {\n    turned();\n}\n\nfn turned() {\n    drop(1);\n}\n",
        ),
        ("broken", "fn main() {\n    missing();\n}\n"),
    ] {
        let name = folder.rsplit('/').next().ok_or("a name")?;
        program.write(&format!("{folder}/Cargo.toml"), &alone(name))?;
        program.write(&format!("{folder}/src/main.rs"), code)?;
        program.lock_in(folder)?;
    }
    let named = "[[bin]]\nname = \"hammer\"\npath = \"src/main.rs\"\n";
    program.write("onchain/tool/Cargo.toml", &(alone("tool") + named))?;
    let base = program.clone.path().commit_all("the program").parse()?;
    program.write(
        "onchain/tool/src/main.rs",
        "fn main() {\n    turned();\n}\n\nfn turned() {\n    drop(2);\n}\n",
    )?;
    let index = program.indexed()?;
    let asked = Asked {
        clone: program.clone.path(),
        base,
        head: index.commit().clone(),
    };
    let changed = index.reaches(&asked, None, &System::default())?.changed;
    let ways: Vec<String> = changed
        .iter()
        .flat_map(|one| &one.ways)
        .map(|way| way.told())
        .collect();
    assert_eq!(ways, ["Command hammer: main"]);
    let gaps = String::from_utf8(index.written()?)?;
    assert!(
        gaps.contains("The code below `broken/` was not read: error[E0425]"),
        "{gaps}"
    );
    Ok(())
}

/// Breaks: take a function that stood before the change for new, where that commit does not compile; or one that the change
/// adds for old.
#[test]
fn what_stood_in_a_commit_that_does_not_compile_is_not_new() -> Outcome {
    let heats = "pub fn heats() -> u8 {\n    1\n}\n";
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[package]\nname = \"kiln\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
        ("src/lib.rs", &format!("{heats}pub fn lost(_: Gone) {{}}\n")),
    ])?;
    let before = program.indexed()?;
    let cools = "pub fn cools() {}\n";
    program.write("src/lib.rs", &format!("{}{cools}", heats.replace('1', "2")))?;
    program.write("src/bin/fires.rs", "fn main() {}\n")?;
    let index = program.indexed()?;
    let asked = Asked {
        clone: program.clone.path(),
        base: before.commit().clone(),
        head: index.commit().clone(),
    };
    let reached = index.reaches(&asked, Some(&before), &System::default())?;
    let changed: Vec<_> = reached
        .changed
        .iter()
        .map(|one| (one.name.as_str(), one.new))
        .collect();
    assert_eq!(changed, [("main", true), ("heats", false), ("cools", true)]);
    Ok(())
}

/// Breaks: compile a commit again each hour for a workspace that never compiles; or never again where a host gave no answer.
#[test]
fn only_what_may_pass_brings_another_try() -> Outcome {
    let program = Program::new()?;
    program.write("aside/src/lib.rs", "")?;
    program.write("aside/.cargo/config.toml", "[net]\nretry = 0\n")?;
    let lock = "version = 4\n\n[[package]]\nname = \"aside\"\nversion = \"0.1.0\"\n";
    program.write("aside/Cargo.lock", lock)?;
    for (from, later) in [
        ("path = \"laid\"", false),
        ("git = \"https://127.0.0.1:1/laid\"", true),
    ] {
        let manifest = format!(
            "[package]\nname = \"aside\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nlaid = {{ {from} }}\n[workspace]\n"
        );
        program.write("aside/Cargo.toml", &manifest)?;
        let index = program.indexed()?;
        let may_grow = index.may_grow();
        let index = String::from_utf8(index.written()?)?;
        let told = index.split("The code below `aside/` was not read: ").nth(1);
        let told: String = told.ok_or("no word of it")?.chars().take(400).collect();
        assert_eq!(may_grow, later, "{from}: {told}");
    }
    Ok(())
}

/// Runs what the system runs, with a cargo that tells its errors in another tongue: what a program quotes stays.
struct Reworded;

impl CommandRunner for Reworded {
    fn run(&self, command: &co_core::Command) -> Result<Done, RunError> {
        let done = System::default().run(command)?;
        let said = String::from_utf8_lossy(&done.stderr);
        let said: Vec<String> = said
            .lines()
            .map(|line| match line.split_once('`') {
                Some((_, quoted)) if line.starts_with("error") => {
                    format!("error: non `{quoted}")
                }
                None if line.starts_with("error") => "error: non".to_owned(),
                _ => line.replace("Caused by:", "Perche:"),
            })
            .collect();
        Ok(Done {
            stderr: said.join("\n").into_bytes(),
            ..done
        })
    }
}

/// Break: tell of a package that comes by ssh, where no connection comes about, that a network kept it away.
#[test]
fn a_package_by_ssh_is_told_to_need_a_key() -> Outcome {
    const TOP: &str =
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let program = Program::of(&[
        ("src/lib.rs", ""),
        (".cargo/config.toml", "[net]\nretry = 0\n"),
        ("Cargo.toml", TOP),
    ])?;
    let by_ssh = "[dependencies]\nlaid = { git = \"ssh://git@127.0.0.1:1/laid\" }\n";
    program.write("Cargo.toml", &format!("{TOP}{by_ssh}"))?;
    let commit = program.path().commit_all("one by ssh").parse()?;
    let made = program.build().run(&commit, &System::default()).map(drop);
    let refused = made.expect_err("nobody serves it");
    assert_eq!(
        refused.sentence(),
        "error: the package `laid` needs a key, and builds here have none"
    );
    Ok(())
}

/// Runs what the system runs, but that something ends each compiler: cargo tells that in its own words alone, after these
/// messages.
struct Killed(&'static str);

impl CommandRunner for Killed {
    fn run(&self, command: &co_core::Command) -> Result<Done, RunError> {
        if !command.argv().iter().any(|word| word == "check") {
            return System::default().run(command);
        }
        Ok(Done {
            program: "cargo".to_owned(),
            code: Some(101),
            signal: None,
            stdout: format!(
                "{}{{\"reason\":\"build-finished\",\"success\":false}}\n",
                self.0
            )
            .into_bytes(),
            stderr: b"error: non `shop` (lib)\n".to_vec(),
        })
    }
}

/// Breaks: tell by a sentence of cargo whether another try is worth its time, so that a new version of it changes the answer.
#[test]
fn whose_fault_it_is_goes_by_no_sentence_of_cargo() -> Outcome {
    const TOP: &str =
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let away =
        format!("{TOP}[dependencies]\nlaid = {{ git = \"https://127.0.0.1:1/laid\" }}\n");
    let gone = format!("{TOP}[dependencies]\nlaid = {{ path = \"laid\" }}\n");
    let lock = "version = 4\n\n[[package]]\nname = \"shop\"\nversion = \"0.1.0\"\n";
    let script = "fn main() { std::process::exit(1) }\n";
    for (what, manifest, build, code, lies) in [
        ("a manifest", "[package]\nname = 1\n", None, "", true),
        ("a folder", &gone, None, "", true),
        ("a host", &away, None, "", false),
        ("the code", TOP, None, "fn shut( {}\n", true),
        ("a script", TOP, Some(script), "", true),
    ] {
        let mut files = vec![
            ("Cargo.lock", lock),
            ("src/lib.rs", code),
            (".cargo/config.toml", "[net]\nretry = 0\n"),
            ("Cargo.toml", TOP),
        ];
        files.extend(build.map(|build| ("build.rs", build)));
        let program = Program::of(&files)?;
        program.write("Cargo.toml", manifest)?;
        let commit = program.path().commit_all("what fails").parse()?;
        for runner in [&System::default() as &dyn CommandRunner, &Reworded] {
            let is_final = match program.build().run(&commit, runner) {
                Ok(compiled) => {
                    let index = Index::of_compiled(
                        program.path(),
                        commit.clone(),
                        &compiled,
                        runner,
                    )?;
                    !index.may_grow()
                }
                Err(refused) => refused.lies_in_commit(),
            };
            assert_eq!(is_final, lies, "{what}");
        }
    }
    Ok(())
}

/// Breaks: blame a change that moves a workspace for the folder that a `.gitignore` of the repository keeps out of each commit;
/// or blame none where only a folder of the same name elsewhere is kept out, or where the commit lacks another one too.
#[test]
fn a_folder_that_git_ignores_is_no_fault_of_a_change() -> Outcome {
    const TOP: &str = "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\nexclude = [\"tools\"]\n";
    let tool = |needs: &str| {
        format!(
            "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\nexclude = [\"source\", \"more\"]\n\n[dependencies]\n{needs}"
        )
    };
    let lock = "version = 4\n\n[[package]]\nname = \"tool\"\nversion = \"0.1.0\"\n";
    let laid = "laid = { path = \"source/laid\" }\n";
    let both = format!("{laid}more = {{ path = \"more\" }}\n");
    for (to, needs, is_blamed) in [
        ("tools/2", laid, false),
        ("tools/held/2", laid, true),
        ("tools/2", &*both, true),
    ] {
        let program = Program::of(&[
            ("Cargo.toml", TOP),
            ("src/lib.rs", ""),
            ("tools/.gitignore", "/*/source\n"),
            ("tools/1/Cargo.toml", &tool(laid)),
            ("tools/1/Cargo.lock", lock),
            ("tools/1/src/lib.rs", ""),
        ])?;
        let base = program.indexed()?;
        fs::remove_dir_all(program.path().join("tools/1"))?;
        for (file, text) in [
            ("Cargo.toml", &*tool(needs)),
            ("Cargo.lock", lock),
            ("src/lib.rs", ""),
        ] {
            program.write(&format!("{to}/{file}"), text)?;
        }
        let head = program.indexed()?;
        for (index, folder) in [(&base, "tools/1"), (&head, to)] {
            let told = format!("The code below `{folder}/` was not read");
            let text = String::from_utf8(index.written()?)?;
            assert!(text.contains(&told), "{text}");
        }
        let state = tempfile::tempdir()?;
        let shelf = Shelf::of(state.path(), &"a/shop".parse()?);
        shelf.keep(&base, None)?;
        shelf.keep(&head, Some(base.commit()))?;
        let fault = shelf.fault(head.commit(), None)?;
        assert_eq!(fault.is_some(), is_blamed, "{to} {needs}: {fault:?}");
    }
    Ok(())
}

/// Breaks: let a change off that itself makes a workspace need a folder which git ignores, where the commit before it was read;
/// read nothing of the change that mends the settings alone; or take an index that lacks all code for one that names callers.
#[test]
fn a_change_that_first_needs_an_ignored_folder_is_at_fault() -> Outcome {
    const TOP: &str = "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\nexclude = [\"tool\"]\n";
    const TOOL: &str = "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\nexclude = [\"source\"]\n\n[dependencies]\n";
    let program = Program::of(&[
        ("Cargo.toml", TOP),
        ("src/lib.rs", ""),
        (".gitignore", "/tool/source\n"),
        ("tool/Cargo.toml", TOOL),
        (
            "tool/Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"tool\"\nversion = \"0.1.0\"\n",
        ),
        ("tool/src/lib.rs", "pub fn turn() {}\n"),
    ])?;
    let whole = program.indexed()?;
    let laid = format!("{TOOL}laid = {{ path = \"source/laid\" }}\n");
    program.write("tool/Cargo.toml", &laid)?;
    let broken = program.indexed()?;
    program.write("tool/src/lib.rs", "pub fn turns() {}\n")?;
    let later = program.indexed()?;
    let state = tempfile::tempdir()?;
    let shelf = Shelf::of(state.path(), &"a/shop".parse()?);
    shelf.keep(&whole, None)?;
    shelf.keep(&broken, Some(whole.commit()))?;
    shelf.keep(&later, Some(broken.commit()))?;
    let fault = shelf.fault(broken.commit(), None)?;
    let told = "The code below `tool/` was not read";
    assert!(
        fault.as_ref().is_some_and(|why| why.contains(told)),
        "{fault:?}"
    );
    // The next change finds the folder unread.
    assert_eq!(shelf.fault(later.commit(), None)?, None);
    let with_callers =
        shelf.last_with_callers(program.path(), later.commit(), &System::default())?;
    assert_eq!(with_callers.as_ref(), Some(whole.commit()));
    program.write("tool/Cargo.toml", TOOL)?;
    let mended = program.indexed()?;
    let asked = Asked {
        clone: program.path(),
        base: later.commit().clone(),
        head: mended.commit().clone(),
    };
    assert_eq!(shelf.touches_code(&asked, &System::default())?, Some(true));
    Ok(())
}

/// Breaks: hold a commit for one that does not compile where something ended the compiler, and never read it again; or do so
/// where another package's build script was compiled by then and had not run.
#[test]
fn a_compiler_that_something_ended_is_started_again() -> Outcome {
    let program = Program::new()?;
    let commit = program.path().commit_all("the program").parse()?;
    let unrun = r#"{"reason":"compiler-artifact","package_id":"path+file:///away/aside#aside@0.1.0","target":{"name":"build-script-build","kind":["custom-build"],"src_path":"/away/aside/build.rs"},"profile":{"test":false}}
"#;
    for messages in ["", unrun] {
        let made = program.build().run(&commit, &Killed(messages)).map(drop);
        let refused = made.expect_err("nothing was compiled");
        assert!(!refused.lies_in_commit(), "{messages}: {refused}");
    }
    program.build().run(&commit, &System::default())?;
    Ok(())
}

/// Breaks: read a commit of ours whose lock file lacks what a manifest asks for, though nobody can build that as it stands;
/// take the file that cargo mended in the checkout for the commit's at the next try; or look for it by a path that has a link in
/// it, which cargo's own has not.
#[test]
fn a_lock_file_behind_its_manifest_is_told_at_each_try() -> Outcome {
    let program = Program::new()?;
    let shop = fs::read_to_string(program.path().join("shop/Cargo.toml"))?;
    let later = shop.replace("version = \"0.1.0\"", "version = \"0.2.0\"");
    assert_ne!(later, shop);
    program.write("shop/Cargo.toml", &later)?;
    let commit = program.path().commit_all("without its lock file").parse()?;
    let beside = tempfile::tempdir()?;
    let linked = beside.path().join("linked");
    symlink(program.kept.path(), &linked)?;
    let machine = System::default();
    for folder in [program.kept.path(), program.kept.path(), &linked] {
        let build = Build {
            folder,
            ..program.build()
        };
        let compiled = build.run(&commit, &machine)?;
        let index =
            Index::of_compiled(program.path(), commit.clone(), &compiled, &machine)?;
        assert_eq!(
            index.lacks()?,
            "error: its Cargo.lock is behind its Cargo.toml",
            "{}",
            folder.display()
        );
    }
    Ok(())
}

/// Breaks: tell the first line of cargo's error alone, which names the package and not what is wrong with it; or compile the
/// commit again for a folder that it does not hold.
#[test]
fn a_package_that_cargo_does_not_get_is_told_with_the_cause() -> Outcome {
    let program = Program::new()?;
    program.write(
        "aside/Cargo.toml",
        "[package]\nname = \"aside\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )?;
    program.write("aside/src/lib.rs", "")?;
    program.write(
        "Cargo.toml",
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\npath = \"shop/src/other/below.rs\"\n[dependencies]\naside = { path = \"aside\" }\n[workspace]\n",
    )?;
    program.lock()?;
    fs::remove_dir_all(program.clone.path().join("aside"))?;
    let commit = program.clone.path().commit_all("a gap").parse()?;
    assert_eq!(
        program.lacks(&commit)?,
        "error: failed to load manifest for dependency `aside`: No such file or directory (os error 2)"
    );
    Ok(())
}

/// Breaks: tell of a build script only that it failed, and not what it lacks; or take a line that it wrote before that.
#[test]
fn a_build_script_that_fails_is_told_in_its_own_words() -> Outcome {
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
        ("src/lib.rs", ""),
    ])?;
    for ends in [
        "panic!(\"llvm-config is not installed\\nsee the README\")",
        "{ eprintln!(\"llvm-config is not installed\"); std::process::exit(1) }",
    ] {
        let script =
            format!("fn main() {{\n    eprintln!(\"looks for it\");\n    {ends}\n}}\n");
        program.write("build.rs", &script)?;
        let commit = program.clone.path().commit_all("a script").parse()?;
        let told = program.lacks(&commit)?;
        assert!(
            told.starts_with("error: failed to run custom build command for `top v0.1.0")
                && told.ends_with("`: llvm-config is not installed"),
            "{told}"
        );
    }
    Ok(())
}

/// Breaks: refuse a repository that keeps no `Cargo.lock`; write one to the clone; or keep ours where a later commit brings
/// its own.
#[test]
fn a_repository_without_a_lock_file_is_read() -> Outcome {
    let program = Program::new()?;
    let clone = program.clone.path();
    fs::remove_file(clone.join("Cargo.lock"))?;
    let index = program.indexed()?;
    assert!(String::from_utf8(index.written()?)?.contains("shop::"));
    assert!(!clone.join("Cargo.lock").exists());
    let shop = fs::read_to_string(clone.join("shop/Cargo.toml"))?;
    let later = shop.replace("version = \"0.1.0\"", "version = \"0.2.0\"");
    assert_ne!(later, shop);
    program.write("shop/Cargo.toml", &later)?;
    program.lock()?;
    program.indexed()?;
    Ok(())
}

/// Break: look for the lock file that cargo wrote beside the package that was asked for, though that one names a workspace
/// elsewhere: each later copy would have cargo choose the versions anew.
#[test]
fn the_lock_file_of_a_workspace_that_a_package_names_is_handed_on() -> Outcome {
    let program = Program::below(
        "root",
        &[
            (
                "root/Cargo.toml",
                "[workspace]\nmembers = [\"../one\"]\nresolver = \"3\"\n",
            ),
            (
                "one/Cargo.toml",
                "[package]\nname = \"one\"\nversion = \"0.1.0\"\nedition = \"2024\"\nworkspace = \"../root\"\n",
            ),
            ("one/src/lib.rs", "pub fn told() {}\n"),
        ],
    )?;
    fs::remove_file(program.path().join("root/Cargo.lock"))?;
    let index = String::from_utf8(program.indexed()?.written()?)?;
    assert!(index.contains(r#""name":"told""#), "{index}");
    let handed_on = program.kept().join("checkout/root/Cargo.lock");
    assert!(fs::read_to_string(handed_on)?.contains("name = \"one\""));
    Ok(())
}

/// Breaks: take a package below another one for a workspace of its own, though it has no lock file; read the first folder
/// alone; or leave out those without a lock file where one has it.
#[test]
fn each_outermost_package_and_each_with_a_lock_file_is_a_workspace() -> Outcome {
    let package = |name: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n")
    };
    let program = Program::of(&[("Cargo.toml", &package("above")), ("src/lib.rs", "")])?;
    let clone = program.clone.path();
    for file in ["Cargo.toml", "Cargo.lock"] {
        fs::remove_file(clone.join(file))?;
    }
    for (folder, name) in [("one", "one"), ("one/inner", "inner"), ("two", "two")] {
        program.write(&format!("{folder}/Cargo.toml"), &package(name))?;
        let code = format!("pub fn told_by_{name}() {{}}\n");
        program.write(&format!("{folder}/src/lib.rs"), &code)?;
    }
    for inner_is_read in [false, true] {
        if inner_is_read {
            program.lock_in("one/inner")?;
        }
        let index = String::from_utf8(program.indexed()?.written()?)?;
        for (name, is_read) in [("one", true), ("inner", inner_is_read), ("two", true)] {
            assert_eq!(
                index.contains(&format!("told_by_{name}")),
                is_read,
                "{name}: {index}"
            );
        }
    }
    Ok(())
}

/// Break: compile the packages of one depth in the order of their names, so that the first one, which has to compile, may be
/// one without its versions.
#[test]
fn of_packages_as_deep_the_one_with_a_lock_file_comes_first() -> Outcome {
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[package]\nname = \"two\"\nversion = \"0.1.0\"\n",
        ),
        ("src/lib.rs", ""),
    ])?;
    let clone = program.clone.path();
    for file in ["Cargo.toml", "Cargo.lock"] {
        fs::remove_file(clone.join(file))?;
    }
    for (name, code) in [
        ("one", "missing!();\n"),
        ("two", "pub fn told_by_two() {}\n"),
    ] {
        let manifest = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n");
        program.write(&format!("{name}/Cargo.toml"), &manifest)?;
        program.write(&format!("{name}/src/lib.rs"), code)?;
    }
    program.lock_in("two")?;
    let index = String::from_utf8(program.indexed()?.written()?)?;
    assert!(index.contains("told_by_two"), "{index}");
    Ok(())
}

/// Break: start cargo where there is no `Cargo.toml`.
#[test]
fn code_without_a_workspace_is_told_so() -> Outcome {
    let program = Program::new()?;
    let why = |said: &str| -> Outcome {
        let done = program.compile(&program.clone.path().commit_all("less"))?;
        let told = String::from_utf8_lossy(&done.stderr).into_owned();
        assert!(!done.status.success() && told.contains(said), "{told}");
        assert!(!program.kept.path().join("checkout").exists());
        Ok(())
    };
    let clone = program.clone.path();
    fs::rename(clone.join("Cargo.lock"), clone.join("shop/src/Cargo.lock"))?;
    for file in [
        "Cargo.toml",
        "lend/Cargo.toml",
        "shop/Cargo.toml",
        "axum/Cargo.toml",
        "clap/Cargo.toml",
        "clap_derive/Cargo.toml",
    ] {
        fs::remove_file(clone.join(file))?;
    }
    why("holds no code that can be read here")
}

/// Break: tell of code that does not compile, and not that the project names another compiler than the one that read it.
#[test]
fn a_project_that_names_another_compiler_is_told_so() -> Outcome {
    let program = Program::of(&BROKEN)?;
    for (file, text) in [
        ("rust-toolchain.toml", "[toolchain]\nchannel = \"1.70.0\"\n"),
        ("rust-toolchain", "1.70.0\n"),
    ] {
        program.write(file, text)?;
        let part = String::from_utf8(program.indexed()?.written()?)?;
        assert!(
            part.contains("E0425") && part.contains("names Rust `1.70.0`"),
            "{part}"
        );
    }
    let program = Program::new()?;
    program.write("rust-toolchain", "nightly-2026-12-14\n")?;
    let whole = String::from_utf8(program.indexed()?.written()?)?;
    assert!(!whole.contains("nightly-2026"), "{whole}");
    program.write("shop/src/lib.rs", "fn broken() {\n    missing();\n}\n")?;
    let part = String::from_utf8(program.indexed()?.written()?)?;
    assert!(part.contains("names Rust `nightly-2026-12-14`"), "{part}");
    Ok(())
}

/// Break: read nothing of a project that a nightly compiler builds.
#[test]
fn code_for_a_nightly_is_read() -> Outcome {
    let program = Program::new()?;
    program.write(
        "lend/src/lib.rs",
        "#![feature(never_type)]\n\npub fn ends() -> ! {\n    loop {}\n}\n",
    )?;
    program.write("shop/src/lib.rs", "pub fn opens() {}\n")?;
    program.write("shop/src/main.rs", "fn main() {\n    lend::ends()\n}\n")?;
    program.write("shop/tests/plain.rs", "")?;
    let index = String::from_utf8(program.indexed()?.written()?)?;
    assert!(index.contains(r#""name":"ends""#), "{index}");
    assert!(!index.contains("not read"), "{index}");
    Ok(())
}

/// Breaks: give no index where nothing compiles; keep the error to itself; or take such a commit for one that callers are
/// asked of.
#[test]
fn code_of_which_nothing_compiles_still_has_an_index() -> Outcome {
    let program = Program::of(&BROKEN)?;
    let (file, text) = BROKEN[1];
    program.write(file, "")?;
    let first = program.indexed()?;
    program.write(file, text)?;
    let broken = program.indexed()?;
    let text = String::from_utf8(broken.written()?)?;
    let said = "The code of the top folder was not read: error[E0425]";
    assert!(
        text.contains(said) && text.contains(r#""items":[]"#),
        "{text}"
    );

    let state = tempfile::tempdir()?;
    let shelf = Shelf::of(state.path(), &"a/shop".parse()?);
    shelf.keep(&first, None)?;
    shelf.keep(&broken, None)?;
    let (place, runner) = (program.path(), System::default());
    let with_callers = shelf.last_with_callers(place, broken.commit(), &runner)?;
    assert_eq!(with_callers.as_ref(), Some(first.commit()));
    let indexed = shelf.last_indexed(place, broken.commit(), &runner)?;
    assert_eq!(indexed.as_ref(), Some(broken.commit()));
    Ok(())
}

/// A program whose only crate does not compile.
const BROKEN: [(&str, &str); 2] = [
    (
        "Cargo.toml",
        "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n",
    ),
    ("src/lib.rs", "fn broken() {\n    missing();\n}\n"),
];

/// Break: let cargo end at the first crate that does not compile, though others are yet to begin.
#[test]
fn crates_that_begin_after_one_failed_are_read() -> Outcome {
    let program = Program::of(&BROKEN)?;
    let members: Vec<String> =
        (0..6).map(|number| format!("\"chain{number}\"")).collect();
    let above = format!("{}members = [{}]\n", BROKEN[0].1, members.join(", "));
    program.write("Cargo.toml", &above)?;
    // Each waits for the one before it.
    for number in 0..6 {
        let before = match number {
            0 => String::new(),
            _ => format!("chain{0} = {{ path = \"../chain{0}\" }}\n", number - 1),
        };
        let manifest = format!(
            "[package]\nname = \"chain{number}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\n{before}"
        );
        program.write(&format!("chain{number}/Cargo.toml"), &manifest)?;
        program.write(&format!("chain{number}/src/lib.rs"), "pub fn stands() {}\n")?;
    }
    program.lock()?;
    let index = String::from_utf8(program.indexed()?.written()?)?;
    assert!(index.contains(r#""file":"chain5/src/lib.rs""#), "{index}");
    assert!(!index.contains("The code below `chain"), "{index}");
    Ok(())
}

/// Breaks: throw away a workspace that compiles since the one above it does not, whether the compiler or cargo itself refuses
/// that; or tell nothing of that one.
#[test]
fn a_workspace_is_read_below_one_that_does_not_compile() -> Outcome {
    let program = Program::of(&BROKEN)?;
    program.write(
        "tool/Cargo.toml",
        "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n",
    )?;
    program.write(
        "tool/src/main.rs",
        "fn main() {\n    turned();\n}\n\nfn turned() {}\n",
    )?;
    program.lock_in("tool")?;
    let index = String::from_utf8(program.indexed()?.written()?)?;
    assert!(index.contains(r#""name":"turned""#), "{index}");
    assert!(
        index.contains("The code of the top folder was not read: error[E0425]"),
        "{index}"
    );
    let needs = format!(
        "{}[dependencies]\nlaid = {{ path = \"laid\" }}\n",
        BROKEN[0].1
    );
    program.write("Cargo.toml", &needs)?;
    let index = program.indexed()?;
    assert!(!index.may_grow());
    let index = String::from_utf8(index.written()?)?;
    assert!(index.contains(r#""name":"turned""#), "{index}");
    assert!(
        index.contains("The code of the top folder was not read: error"),
        "{index}"
    );
    Ok(())
}

/// Break: let git take the repository from the names that a hook hands on.
#[test]
fn started_from_a_hook_it_writes_nothing_to_the_clone() -> Outcome {
    let program = Program::new()?;
    program.indexed()?;
    let clone = program.clone.path();
    let first = clone.head();
    program.write("shop/src/lib.rs", &SHOP.replace("    80\n", "    81\n"))?;
    let second = clone.commit_all("another size");
    let index = clone.join(".git/index");
    let staged = fs::read(&index)?;
    let mut compile = program.compiling(&first);
    let made = compile
        .env("GIT_DIR", clone.join(".git"))
        .env("GIT_INDEX_FILE", &index)
        .output()?;
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    assert_eq!(clone.head(), second);
    assert_eq!(fs::read(&index)?, staged);
    assert_eq!(
        Index::read(fs::read(program.index())?.as_slice())?
            .commit()
            .to_string(),
        first
    );
    Ok(())
}

/// Breaks: follow a link that a build left in the place of a crate's facts, or in that of a folder above them.
#[test]
fn a_link_on_the_way_to_the_facts_is_not_followed() -> Outcome {
    // The file itself, its folder, and so on up to the folder of all that is built.
    for above in 0.. {
        let program = Program::of(&[
            (
                "Cargo.toml",
                "[package]\nname = \"one\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
            ),
            ("src/lib.rs", "pub fn one() {}\n"),
        ])?;
        program.indexed()?;
        let facts = program.facts()?;
        let made = facts.first().ok_or("no facts were made")?;
        let linked = made.ancestors().nth(above).ok_or("no folder")?;
        if linked == program.kept.path() {
            assert!(above > 2, "it stands in folders: {}", made.display());
            break;
        }
        let outside = tempfile::tempdir()?;
        let to = outside.path().join("moved");
        fs::rename(linked, &to)?;
        symlink(&to, linked)?;
        program.write("notes.md", "Nothing of the code changes.\n")?;
        let commit = program.clone.path().commit_all("a note").parse()?;
        let refused = program.refused(&commit).to_string();
        let linked = linked.display();
        assert!(refused.contains("no facts"), "{linked}: {refused}");
        assert!(to.exists(), "{linked}: what the link leads to is gone");
    }
    Ok(())
}

/// Break: take a crate that cargo calls built for one with a list.
#[test]
fn a_crate_without_its_list_is_built_anew() -> Outcome {
    let program = Program::new()?;
    program.indexed()?;
    for file in program.facts()? {
        fs::remove_file(file)?;
    }
    let commit = program.clone.path().head();
    let refused = program.compile(&commit)?;
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(
        said.contains("its build is taken away, so run it again"),
        "{said}"
    );
    let again = program.compile(&commit)?;
    assert!(
        again.status.success(),
        "{}",
        String::from_utf8_lossy(&again.stderr)
    );
    Ok(())
}

/// Runs what the system runs, but for the program that starts a sandbox: there is none.
struct NoSandbox;

impl CommandRunner for NoSandbox {
    fn run(&self, command: &co_core::Command) -> Result<Done, RunError> {
        let command = command.clone();
        let words: Vec<String> = command
            .argv()
            .iter()
            .map(|word| word.replace(SANDBOX, "/nothing"))
            .collect();
        System::default().run(&command.with_argv(words))
    }
}

/// Break: let a build in its caller's fence start the wrapper that cargo's settings above its folder name, as a cache of whole
/// crates, which refuses incremental ones.
#[test]
fn a_build_in_its_caller_s_fence_takes_no_wrapper_from_above() -> Outcome {
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
        ("src/lib.rs", ""),
    ])?;
    let above = program.kept.path().join(".cargo");
    fs::create_dir(&above)?;
    let named = "[build]\nrustc-wrapper = \"/nowhere/wrapper\"\n";
    fs::write(above.join("config.toml"), named)?;
    let commit: Sha = program.path().commit_all("the program").parse()?;
    let build = Build {
        whose: Whose::Within(Bounds::default()),
        ..program.build()
    };
    build.run(&commit, &System::default())?;
    assert!(above.join("config.toml").exists(), "nothing was named");
    Ok(())
}

/// Break: compile in the open where the sandbox does not start.
#[test]
fn without_a_sandbox_nothing_compiles_that_belongs_in_a_fence() -> Outcome {
    let program = Program::new()?;
    program.write("lend/build.rs", "fn main() {}\n")?;
    let commit = program.clone.path().commit_all("the program").parse()?;
    let kept = program.kept.path().canonicalize()?;
    for whose in [Whose::Fenced, Whose::Others] {
        let build = Build {
            clone: program.clone.path(),
            folder: &kept,
            program: env!("CARGO_BIN_EXE_co-callers").as_ref(),
            clippy: &crate::CLIPPY,
            compiler: Compiler::SERVES,
            toolchain: None,
            read_by: &USUAL,
            typescript: crate::NOWHERE.as_ref(),
            whose: whose(Bounds::default()),
            opened: Opened::default(),
        };
        let refused = build.run(&commit, &NoSandbox).map(drop);
        let refused = refused.expect_err("no lists").to_string();
        assert!(refused.contains("starts no sandbox here"), "{refused}");
        assert_eq!(fs::read_dir(kept.join("target"))?.count(), 0);
    }
    Ok(())
}

/// A package `name` that needs those of `needs`, which lie beside it.
fn member(name: &str, needs: &[&str]) -> String {
    let needs = needs.iter();
    let needs: String = needs
        .map(|one| format!("{one} = {{ path = \"../{one}\" }}\n"))
        .collect();
    format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\n{needs}"
    )
}

/// Breaks: give each crate the first error of all; or give one that needs a broken crate no word of that.
#[test]
fn each_crate_that_is_missing_has_its_own_reason() -> Outcome {
    let packages = [
        ("one", &[][..], "pub fn one() {\n    missing();\n}\n"),
        ("two", &[], "pub fn two() -> u8 {\n    \"\"\n}\n"),
        ("above", &["two"], "pub fn above() {}\n"),
        ("over", &["above"], "pub fn over() {}\n"),
        ("beside", &["one"], "pub fn beside() {}\n"),
        ("script", &[], "pub fn script() {}\n"),
        ("whole", &[], "pub fn whole() {}\n"),
    ];
    let members: Vec<String> = packages.map(|(name, ..)| format!("\"{name}\"")).into();
    let top = format!(
        "[workspace]\nmembers = [{}]\nresolver = \"3\"\n",
        members.join(", ")
    );
    let mut files = vec![("Cargo.toml".to_owned(), top)];
    for (name, needs, code) in packages {
        files.push((format!("{name}/Cargo.toml"), member(name, needs)));
        files.push((format!("{name}/src/lib.rs"), code.to_owned()));
    }
    let fails = "fn main() {\n    panic!(\"no such tool\");\n}\n";
    files.push(("script/build.rs".to_owned(), fails.to_owned()));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(file, text)| (file.as_str(), text.as_str()))
        .collect();
    let index = String::from_utf8(Program::of(&files)?.indexed()?.written()?)?;
    for (name, why) in [
        ("one", "error[E0425]"),
        ("two", "error[E0308]"),
        ("above", "error[E0308]"),
        ("over", "error[E0308]"),
        ("beside", "error[E0425]"),
        ("script", "error: failed to run custom build command"),
    ] {
        let told = format!("The code below `{name}` was not read: {why}");
        assert!(index.contains(&told), "{told}: {index}");
    }
    assert!(index.contains("no such tool"), "{index}");
    assert!(!index.contains("The code below `whole`"), "{index}");
    Ok(())
}

/// Breaks: end a crate at a lint that it denies or forbids, in its code or in its manifest; or pass what no compiler takes.
#[test]
fn a_crate_that_denies_what_clippy_finds_is_read() -> Outcome {
    let warned = "pub fn ends() -> u32 {\n    return 1;\n}\n";
    let crates = [
        ("lint", "#![deny(clippy::all)]\n", "", warned),
        ("warning", "#![deny(warnings)]\n", "", warned),
        ("forbidden", "#![forbid(clippy::all)]\n", "", warned),
        ("listed", "", "[lints.clippy]\nall = \"deny\"\n", warned),
        (
            "broken",
            "#![deny(warnings)]\n",
            "",
            "fn broken() {\n    missing();\n}\n",
        ),
    ];
    let members = crates.map(|(name, ..)| format!("\"{name}\"")).join(", ");
    let top = format!("[workspace]\nmembers = [{members}]\nresolver = \"3\"\n");
    let mut files = vec![("Cargo.toml".to_owned(), top)];
    for (name, head, lints, code) in crates {
        let manifest = format!("{}{lints}", member(name, &[]));
        files.push((format!("{name}/Cargo.toml"), manifest));
        files.push((format!("{name}/src/lib.rs"), format!("{head}{code}")));
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(file, text)| (file.as_str(), text.as_str()))
        .collect();
    let index = String::from_utf8(Program::of(&files)?.indexed()?.written()?)?;
    for (name, ..) in crates {
        let unread = index.contains(&format!("The code below `{name}` was not read"));
        assert_eq!(unread, name == "broken", "{name}: {index}");
    }
    assert!(
        index.contains("The code below `broken` was not read: error[E0425]"),
        "{index}"
    );
    Ok(())
}

/// Break: tell of a program or a test whose features are on by themselves that cargo passes over it.
#[test]
fn what_needs_a_feature_that_is_on_is_missing_where_it_does_not_compile() -> Outcome {
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n\n[features]\ndefault = [\"all\"]\nall = [\"cli\"]\ncli = []\nmore = []\n\n[[bin]]\nname = \"run\"\nrequired-features = [\"cli\"]\n\n[[bin]]\nname = \"late\"\nrequired-features = [\"more\"]\n\n[[test]]\nname = \"checks\"\nrequired-features = [\"cli\"]\n",
        ),
        ("src/lib.rs", "pub fn opens() {}\n"),
        ("src/bin/run.rs", "fn main() {\n    missing();\n}\n"),
        ("src/bin/late.rs", "fn main() {}\n"),
        (
            "tests/checks.rs",
            "#[test]\nfn checks() {\n    gone();\n}\n",
        ),
    ])?;
    let index = String::from_utf8(program.indexed()?.written()?)?;
    let lacks = index.split(r#""lacks":["#).nth(1).ok_or("no list")?;
    for (text, told) in [
        (
            &*index,
            "The code of `src/bin/run.rs` was not read: error[E0425]",
        ),
        (
            lacks,
            "The tests of `tests/checks.rs` were not read: error[E0425]",
        ),
        (
            &*index,
            "`src/bin/late.rs` was not read: cargo compiles it only with `more`.",
        ),
    ] {
        assert!(text.contains(told), "{told}: {index}");
    }
    Ok(())
}

/// Break: throw away what a stable compiler read, where the same as by a nightly reads less.
#[test]
fn a_try_as_by_a_nightly_takes_nothing_away() -> Outcome {
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"asks\", \"night\", \"user\"]\nresolver = \"3\"\n",
        ),
        ("asks/Cargo.toml", &member("asks", &[])),
        (
            "asks/build.rs",
            "fn main() {\n    println!(\"cargo:rerun-if-env-changed=RUSTC_BOOTSTRAP\");\n    assert!(std::env::var_os(\"RUSTC_BOOTSTRAP\").is_none(), \"it is no nightly\");\n}\n",
        ),
        ("asks/src/lib.rs", "pub fn asked() {}\n"),
        ("user/Cargo.toml", &member("user", &["asks"])),
        (
            "user/src/lib.rs",
            "pub fn used() {\n    asks::asked();\n}\n",
        ),
        ("night/Cargo.toml", &member("night", &[])),
        (
            "night/src/lib.rs",
            "#![feature(never_type)]\n\npub fn ends() -> ! {\n    loop {}\n}\n",
        ),
    ])?;
    let index = String::from_utf8(program.indexed()?.written()?)?;
    for name in ["asked", "used"] {
        assert!(index.contains(&format!(r#""name":"{name}""#)), "{index}");
    }
    assert!(
        index.contains("The code below `night` was not read: error[E0554]"),
        "{index}"
    );
    Ok(())
}

/// Breaks: count a caller that was not read as none, where the change breaks its crate or where that was broken before; or
/// tell nothing any more of a function that no code names.
#[test]
fn a_function_that_unread_code_names_has_a_caller() -> Outcome {
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"kit\", \"one\", \"two\"]\nresolver = \"3\"\n",
        ),
        ("kit/Cargo.toml", &member("kit", &[])),
        ("kit/src/lib.rs", "pub fn kept() {}\n\npub fn used() {}\n"),
        ("one/Cargo.toml", &member("one", &["kit"])),
        ("one/src/main.rs", "fn main() {\n    kit::kept();\n}\n"),
        ("two/Cargo.toml", &member("two", &["kit"])),
        ("two/src/main.rs", "fn main() {\n    kit::used();\n}\n"),
    ])?;
    let brings = |after: &Index, before: &Index| -> Outcome<Vec<String>> {
        let touched = ["kit/src/lib.rs", "two/src/main.rs"].into();
        let finds = after.brings(before, &touched).ok_or("no lints")?;
        Ok(finds.into_iter().map(|find| find.says).collect())
    };
    let whole = program.indexed()?;
    program.write(
        "two/src/main.rs",
        "fn main() {\n    kit::used();\n    missing();\n}\n",
    )?;
    let broken = program.indexed()?;
    assert_eq!(brings(&broken, &whole)?, Vec::<String>::new());
    program.write(
        "kit/src/lib.rs",
        "pub fn kept() {}\n\npub fn used() {}\n\npub fn added() {}\n\npub fn alone() {}\n",
    )?;
    program.write(
        "two/src/main.rs",
        "fn main() {\n    kit::used();\n    kit::added();\n    missing();\n}\n",
    )?;
    assert_eq!(
        brings(&program.indexed()?, &broken)?,
        ["nothing outside tests calls the new `alone`"]
    );
    Ok(())
}

/// Breaks: read the code as if no feature were on that the settings turn on; have one on in a package that it does not name;
/// call a program not read that it lets cargo compile; or say nothing of one that no package has.
#[test]
fn the_code_behind_a_feature_of_the_settings_is_read() -> Outcome {
    let one = "[package]\nname = \"one\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[features]\nmore = []\nrest = []\n\n[[bin]]\nname = \"late\"\nrequired-features = [\"more\"]\n";
    let two = "[package]\nname = \"two\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[features]\nmore = []\nrest = []\n";
    let hidden = |name: &str| {
        format!(
            "#[cfg(feature = \"more\")]\npub fn {name}_more() {{}}\n#[cfg(feature = \"rest\")]\npub fn {name}_rest() {{}}\n"
        )
    };
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"one\", \"two\"]\nresolver = \"3\"\n",
        ),
        ("one/Cargo.toml", one),
        ("one/src/lib.rs", &hidden("one")),
        ("one/src/bin/late.rs", "fn main() {}\n"),
        ("two/Cargo.toml", two),
        ("two/src/lib.rs", &hidden("two")),
    ])?;
    let commit: Sha = program.path().commit_all("the program").parse()?;
    let told = |features: &[&str]| -> Outcome<String> {
        let features = features.iter().map(|one| one.parse());
        let read_by = ReadBy {
            features: features.collect::<Result<_, _>>()?,
            ..ReadBy::default()
        };
        let build = Build {
            read_by: &read_by,
            ..program.build()
        };
        let index =
            Readers::of(build, program.kept()).index(&commit, &System::default())?;
        Ok(String::from_utf8(index.written()?)?)
    };
    let late = "`one/src/bin/late.rs` was not read";
    // The words between the name of a function and the list of its callers.
    let is_read = |index: &str, name: &str| -> Outcome<bool> {
        let of = index.split(&format!(r#""name":"{name}""#)).nth(1);
        let about = of.and_then(|of| of.split(r#""callers""#).next());
        Ok(!about.ok_or("no such function")?.contains(r#""off":true"#))
    };
    let plain = told(&[])?;
    for name in ["one_more", "one_rest", "two_more", "two_rest"] {
        assert!(!is_read(&plain, name)?, "{name}: {plain}");
    }
    assert!(plain.contains(late), "{plain}");
    let index = told(&["more", "two/rest", "nobody"])?;
    for name in ["one_more", "two_more", "two_rest"] {
        assert!(is_read(&index, name)?, "{name}: {index}");
    }
    assert!(!is_read(&index, "one_rest")?, "{index}");
    assert!(!index.contains(late), "{index}");
    let gap = "No package has the feature `nobody`, which the settings turn on.";
    assert!(index.contains(gap), "{index}");
    assert!(!index.contains("feature `more`"), "{index}");
    Ok(())
}

/// Breaks: take a text for a feature that cargo would read as a word of its own or as several.
#[test]
fn a_feature_is_a_name_or_a_package_and_a_name() {
    for name in ["more", "a-package/more", "with_std+1.0"] {
        let feature = name.parse::<Feature>().expect("a feature");
        assert_eq!(feature.to_string(), name);
    }
    for text in ["", "--all", "a,b", "a b", "/more", "a/", "a/b/c"] {
        assert!(text.parse::<Feature>().is_err(), "{text:?}");
    }
}

/// Code that names variants and fields in each way that there is.
const PARTS: &str = "#[derive(Clone, PartialEq)]
pub enum Kind {
    Push,
    Hook { lines: u8 },
}

pub enum Other {
    Push,
}

pub struct Lamp {
    pub lines: u8,
    pub on: bool,
}

impl Kind {
    pub fn own() -> Kind {
        Self::Push
    }
}

pub fn renamed() -> Kind {
    use Kind::Push as P;
    P
}

pub fn both() -> (Kind, Other) {
    (Kind::Hook { lines: 1 }, Other::Push)
}

pub fn is_push(kind: &Kind) -> bool {
    matches!(kind, Kind::Push)
}

pub fn taken(kind: &Kind, lamp: &Lamp) -> u8 {
    let Lamp { lines, .. } = lamp;
    match kind {
        Kind::Hook { lines: held } => *held,
        _ => *lines,
    }
}

pub fn lit(lamp: &mut Lamp) {
    lamp.on = true;
}
";

/// Breaks: name who uses another variant or field of the type, or one of the same name of another type; miss one behind another
/// name, behind `Self`, in a pattern or where it is set; take a derive for a user; or count a variant's user no more among those
/// of its enum.
#[test]
fn who_names_a_variant_or_a_field_is_told_apart() -> Outcome {
    let program = Program::of(&[
        (
            "Cargo.toml",
            "[package]\nname = \"kinds\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
        ("src/lib.rs", PARTS),
    ])?;
    let index = program.indexed()?;
    for (typed, expected) in [
        (
            "Kind::Push",
            &[("Kind::own", 18), ("renamed", 24), ("is_push", 32)][..],
        ),
        ("Kind::Hook", &[("both", 28), ("taken", 38)]),
        ("Kind::Hook {", &[("both", 28), ("taken", 38)]),
        ("Other::Push", &[("both", 28)]),
        ("Kind::Hook::lines", &[("both", 28), ("taken", 38)]),
        ("Lamp::lines", &[("taken", 36)]),
        (".on", &[("lit", 44)]),
    ] {
        let Meant::Parts(all) = index.meant(typed, None) else {
            return Err(format!("{typed} is no variant and no field").into());
        };
        let users = all.iter().flat_map(|(of, part)| {
            index.around_part(index.around(of), part).reaches.users
        });
        let users: Vec<(String, u32)> = users
            .map(|user| (user.step.name, user.step.at.line))
            .collect();
        let expected: Vec<(String, u32)> = expected
            .iter()
            .map(|(name, line)| ((*name).to_owned(), *line))
            .collect();
        assert_eq!(users, expected, "{typed}");
    }
    let Meant::One(kind, _) = index.meant("Kind", None) else {
        return Err("Kind is no type".into());
    };
    let users = index.around(&kind).reaches.users;
    for name in ["Kind::own", "renamed", "both", "is_push", "taken"] {
        assert!(users.iter().any(|user| user.step.name == name), "{name}");
    }
    Ok(())
}
