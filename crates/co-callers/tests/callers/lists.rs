//! The compiler's own list of a crate's calls. Each test compiles a small workspace of two crates with this toolchain.

use std::{
    error::Error,
    fs,
    os::unix::fs::PermissionsExt as _,
    process::{
        Command,
        Output,
    },
};

use co_callers::lists::{
    COMPILER,
    ENDING,
    FOLDER,
    FORM,
};
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const LEND: &str = "pub trait Whole { fn whole(self) -> u8; }
impl Whole for Result<u8, u8> { fn whole(self) -> u8 { 1 } }
pub struct Sha(pub u8);
pub static LENT: [u8; 2] = [1, 2];
impl From<Sha> for String { fn from(_: Sha) -> String { String::new() } }
pub fn add(_: fn()) {}
#[macro_export]
macro_rules! routes { ($($path:path),*) => { $( $crate::add($path); )* } }
";

/// A call of each kind, a function each.
const KINDS: &str = "use lend::{Sha, Whole as _};
pub struct Cup(u8);
impl Cup { pub fn sip(&self) -> u8 { self.0 } }
pub fn plain() {}
pub fn calls_plain() { plain() }
pub fn calls_method(cup: &Cup) -> u8 { cup.sip() }
pub fn calls_trait(read: Result<u8, u8>) -> u8 { read.whole() }
pub fn turns(sha: Sha) -> String { sha.into() }
pub fn hands_on(cups: &[Cup]) -> Vec<u8> { cups.iter().map(Cup::sip).collect() }
pub fn by_macro() { lend::routes!(plain); }
pub fn in_closure() { (|| plain())() }
pub const SIZE: usize = 3;
pub static TABLE: [u8; 2] = [1, 2];
impl Cup { pub const MOST: u8 = 9; }
pub fn reads_constant() -> usize { SIZE + 1 }
pub fn reads_static() -> u8 { TABLE[0] }
pub fn reads_lent() -> u8 { lend::LENT[0] }
pub fn reads_own_constant() -> u8 { Cup::MOST }
pub fn quotes() -> (&'static str, usize) { (\"const \\\"NONE \", SIZE) }
pub fn long(size: [u8; SIZE]) -> usize { size.len() }
pub fn make() -> Option<Cup> { None }
pub fn names_no_type() { let _made = make(); }
pub fn over_lines(
    cup: Cup,
) -> u8 {
    cup.sip()
}
macro_rules! makes { ($name:ident) => { pub fn $name() { plain() } } }
makes!(made);
pub async fn waits(cup: Cup) -> u8 { std::future::ready(()).await; cup.sip() }
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Derived { pub one: u8, pub text: String }
pub fn writes(one: &Derived) -> String { format!(\"{one:?} {}\", one.text) }
";

/// A workspace whose crate `kinds` holds `code`.
fn workspace(code: &str) -> Outcome<TempDir> {
    let folder = tempfile::tempdir()?;
    let at = |path: &str| folder.path().join(path);
    for (name, code, needs) in [
        ("lend", LEND, ""),
        ("kinds", code, "lend = { path = \"../lend\" }\n"),
    ] {
        fs::create_dir_all(at(name).join("src"))?;
        fs::write(at(name).join("src/lib.rs"), code)?;
        let manifest = format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\n{needs}"
        );
        fs::write(at(name).join("Cargo.toml"), manifest)?;
    }
    fs::write(
        at("Cargo.toml"),
        "[workspace]\nmembers = [\"lend\", \"kinds\"]\nresolver = \"3\"\n",
    )?;
    fs::create_dir(at("lists"))?;
    Ok(folder)
}

/// A folder that holds a program for cargo.
trait Checked {
    /// `cargo check` there, where the program stands before the compiler.
    fn check(&self, incremental: &str) -> Outcome<Output>;

    /// The list of the crate `name`, this user's alone to read.
    fn list(&self, name: &str) -> Outcome<Option<String>>;
}

impl Checked for TempDir {
    fn check(&self, incremental: &str) -> Outcome<Output> {
        let mut cargo = Command::new(env!("CARGO"));
        cargo
        .args(["check", "--workspace", "--offline"])
        .current_dir(self.path())
        .env("CARGO_TARGET_DIR", self.path().join("target"))
        .env("CARGO_INCREMENTAL", incremental)
        // One of the machine, such as sccache, refuses the incremental mode before ours is asked. An empty one is none.
        .env("RUSTC_WRAPPER", "")
        .env("RUSTC_WORKSPACE_WRAPPER", env!("CARGO_BIN_EXE_co-callers"))
        .env(FOLDER, self.path().join("lists"))
        .env(COMPILER, "abc");
        Ok(cargo.output()?)
    }

    fn list(&self, name: &str) -> Outcome<Option<String>> {
        for file in fs::read_dir(self.path().join("lists"))? {
            let path = file?.path();
            let of = path
                .file_name()
                .map(|file| file.to_string_lossy().into_owned())
                .unwrap_or_default();
            if of.starts_with(name) && of.ends_with(ENDING) {
                assert_eq!(
                    fs::metadata(&path)?.permissions().mode() & 0o777,
                    0o600,
                    "{}",
                    path.display()
                );
                return Ok(Some(fs::read_to_string(path)?));
            }
        }
        Ok(None)
    }
}

/// What the list says below the function `name`, but the calls of the standard traits on standard types.
fn below<'l>(list: &'l str, name: &str) -> Vec<&'l str> {
    let lines = list
        .lines()
        .skip_while(|line| {
            line.get(1..)
                .is_none_or(|line| !line.starts_with(&format!("\t{name}\t")))
        })
        .skip(1);
    let own =
        lines.take_while(|line| !line.starts_with("F\t") && !line.starts_with("V\t"));
    own.filter(|line| !line.starts_with("C\t<std::") || line.contains("lend::"))
        .collect()
}

/// Break: leave out any one kind; give a call the place of its function; or name the file of a macro in place of none.
#[test]
fn a_call_of_each_kind_is_listed() -> Outcome {
    let folder = workspace(KINDS)?;
    let checked = folder.check("0")?;
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let list = folder.list("kinds")?.ok_or("no list of kinds")?;
    assert!(list.starts_with(&format!("{FORM}\tkinds\tabc\n")), "{list}");
    assert!(list.contains("F\tplain\tkinds/src/lib.rs:4\n"), "{list}");
    assert!(
        list.contains(
            "F\t<impl at kinds/src/lib.rs:3:1: 3:9>::sip\tkinds/src/lib.rs:3\n"
        ),
        "{list}"
    );
    for (by, expected) in [
        ("calls_plain", "plain\tkinds/src/lib.rs:5"),
        ("calls_method", "Cup::sip\tkinds/src/lib.rs:6"),
        (
            "calls_trait",
            "<std::result::Result<u8, u8> as lend::Whole>::whole\tkinds/src/lib.rs:7",
        ),
        (
            "turns",
            "<lend::Sha as std::convert::Into<std::string::String>>::into\tkinds/src/lib.rs:8",
        ),
        ("hands_on", "Cup::sip\tkinds/src/lib.rs:9"),
        ("in_closure::{closure#0}", "plain\tkinds/src/lib.rs:11"),
    ] {
        assert!(
            below(&list, by).contains(&format!("C\t{expected}").as_str()),
            "{by}: {list}"
        );
    }
    let handed = below(&list, "by_macro");
    assert!(
        handed
            .iter()
            .any(|call| call.starts_with("C\tplain\tlend/src/lib.rs:")),
        "{list}"
    );
    let placed = |line: &str| {
        let line = line.rsplit_once(':').map(|(_, line)| line.parse::<u32>());
        line.is_some_and(|line| line.is_ok())
    };
    assert!(list.lines().skip(1).all(placed), "{list}");
    let standard =
        |line: &str| line.starts_with("C\tstd::") || line.starts_with("C\tcore::");
    assert!(!list.lines().any(standard), "{list}");
    Ok(())
}

/// Break: read functions alone, and who changes a constant is told that nobody reads it.
#[test]
fn a_constant_and_a_static_are_listed_where_they_are_read() -> Outcome {
    let folder = workspace(KINDS)?;
    let checked = folder.check("0")?;
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let list = folder.list("kinds")?.ok_or("no list of kinds")?;
    for (by, expected) in [
        ("reads_constant", vec!["C\tSIZE\tkinds/src/lib.rs:15"]),
        ("reads_lent", vec!["C\tlend::LENT\tkinds/src/lib.rs:17"]),
        ("reads_static", vec!["C\tTABLE\tkinds/src/lib.rs:16"]),
        (
            "reads_own_constant",
            vec!["C\tCup::MOST\tkinds/src/lib.rs:18"],
        ),
        ("quotes", vec!["C\tSIZE\tkinds/src/lib.rs:19"]),
        ("long::{constant#0}", vec!["C\tSIZE\tkinds/src/lib.rs:20"]),
    ] {
        assert_eq!(below(&list, by), expected, "{by}: {list}");
    }
    assert!(list.contains("V\tSIZE\tkinds/src/lib.rs:12\n"), "{list}");
    assert!(list.contains("V\tTABLE\tkinds/src/lib.rs:13\n"), "{list}");
    Ok(())
}

/// Break: take the types that the source names, and a change of `Cup` misses who only holds one.
#[test]
fn a_type_is_listed_where_a_function_holds_it() -> Outcome {
    let folder = workspace(KINDS)?;
    let checked = folder.check("0")?;
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let list = folder.list("kinds")?.ok_or("no list of kinds")?;
    for (by, expected) in [
        ("make", vec!["T\tCup\tkinds/src/lib.rs:21"]),
        (
            "names_no_type",
            vec![
                "T\tCup\tkinds/src/lib.rs:22",
                "C\tmake\tkinds/src/lib.rs:22",
            ],
        ),
        (
            "over_lines",
            vec![
                "T\tCup\tkinds/src/lib.rs:25",
                "C\tCup::sip\tkinds/src/lib.rs:26",
            ],
        ),
        ("made", vec!["C\tplain\tkinds/src/lib.rs:28"]),
        (
            "waits::{closure#0}",
            vec![
                "T\tCup\tkinds/src/lib.rs:30",
                "C\tCup::sip\tkinds/src/lib.rs:30",
            ],
        ),
    ] {
        assert_eq!(below(&list, by), expected, "{by}: {list}");
    }
    Ok(())
}

/// Break: list what the incremental mode compiled, and an unchanged function is in no list.
#[test]
fn the_incremental_mode_is_refused() -> Outcome {
    let folder = workspace(KINDS)?;
    let refused = folder.check("1")?;
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("set CARGO_INCREMENTAL=0"), "{said}");
    assert_eq!(folder.list("kinds")?, None);
    Ok(())
}

/// Break: write the list before the compiler has ended, and that of a crate that does not compile stands for it.
#[test]
fn a_crate_that_does_not_compile_leaves_its_list_as_it_was() -> Outcome {
    let folder = workspace(KINDS)?;
    assert!(folder.check("0")?.status.success());
    let before = folder.list("kinds")?.ok_or("no list of kinds")?;
    fs::write(
        folder.path().join("kinds/src/lib.rs"),
        "pub fn plain() -> u8 {}\n",
    )?;
    let failed = folder.check("0")?;
    let said = String::from_utf8_lossy(&failed.stderr);
    assert!(said.contains("mismatched types"), "{said}");
    assert_eq!(folder.list("kinds")?.as_deref(), Some(before.as_str()));
    let left = fs::read_dir(folder.path().join("lists"))?.count();
    assert_eq!(left, 2, "a list for each crate and nothing else");
    Ok(())
}
