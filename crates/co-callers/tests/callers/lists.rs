//! The compiler's own list of a crate's calls. Each test compiles a small workspace of two crates with this toolchain.

use std::error::Error;
use std::fs;
use std::process::{Command, Output};

use co_callers::lists::{COMPILER, ENDING, FOLDER};
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const LEND: &str = "pub trait Whole { fn whole(self) -> u8; }
impl Whole for Result<u8, u8> { fn whole(self) -> u8 { 1 } }
pub struct Sha(pub u8);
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
";

/// A workspace whose crate `kinds` holds `code`.
fn workspace(code: &str) -> Outcome<TempDir> {
    let folder = tempfile::tempdir()?;
    let at = |path: &str| folder.path().join(path);
    for (name, code, needs) in [("lend", LEND, ""), ("kinds", code, "lend = { path = \"../lend\" }\n")] {
        fs::create_dir_all(at(name).join("src"))?;
        fs::write(at(name).join("src/lib.rs"), code)?;
        let manifest =
            format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\n{needs}");
        fs::write(at(name).join("Cargo.toml"), manifest)?;
    }
    fs::write(
        at("Cargo.toml"),
        "[workspace]\nmembers = [\"lend\", \"kinds\"]\nresolver = \"3\"\n",
    )?;
    fs::create_dir(at("lists"))?;
    Ok(folder)
}

/// `cargo check` there, where the program stands before the compiler.
fn check(folder: &TempDir, incremental: &str) -> Outcome<Output> {
    let mut cargo = Command::new(env!("CARGO"));
    cargo
        .args(["check", "--workspace", "--offline"])
        .current_dir(folder.path())
        .env("CARGO_TARGET_DIR", folder.path().join("target"))
        .env("CARGO_INCREMENTAL", incremental)
        .env("RUSTC_WORKSPACE_WRAPPER", env!("CARGO_BIN_EXE_co-callers"))
        .env(FOLDER, folder.path().join("lists"))
        .env(COMPILER, "abc");
    Ok(cargo.output()?)
}

/// The list of the crate `name`.
fn list(folder: &TempDir, name: &str) -> Outcome<Option<String>> {
    for file in fs::read_dir(folder.path().join("lists"))? {
        let path = file?.path();
        let of = path
            .file_name()
            .map(|file| file.to_string_lossy().into_owned())
            .unwrap_or_default();
        if of.starts_with(name) && of.ends_with(ENDING) {
            return Ok(Some(fs::read_to_string(path)?));
        }
    }
    Ok(None)
}

/// Whom the function `name` calls by `list`, each with its place.
fn called<'l>(list: &'l str, name: &str) -> Vec<&'l str> {
    let mut lines = list
        .lines()
        .skip_while(|line| !line.starts_with(&format!("F\t{name}\t")))
        .skip(1);
    let mut calls = Vec::new();
    while let Some(call) = lines.next().and_then(|line| line.strip_prefix("C\t")) {
        calls.push(call);
    }
    calls
}

/// Break: leave out any one kind; give a call the place of its function; or name the file of a macro in place of none.
#[test]
fn a_call_of_each_kind_is_listed() -> Outcome {
    let folder = workspace(KINDS)?;
    let checked = check(&folder, "0")?;
    assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
    let list = list(&folder, "kinds")?.ok_or("no list of kinds")?;
    assert!(list.starts_with("1\tkinds\tabc\n"), "{list}");
    assert!(list.contains("F\tplain\tkinds/src/lib.rs:4\n"), "{list}");
    assert!(
        list.contains("F\t<impl at kinds/src/lib.rs:3:1: 3:9>::sip\tkinds/src/lib.rs:3\n"),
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
        assert!(called(&list, by).contains(&expected), "{by}: {list}");
    }
    let handed = called(&list, "by_macro");
    assert!(
        handed.iter().any(|call| call.starts_with("plain\tlend/src/lib.rs:")),
        "{list}"
    );
    let standard = |line: &str| line.starts_with("C\tstd::") || line.starts_with("C\tcore::");
    assert!(!list.lines().any(standard), "{list}");
    Ok(())
}

/// Break: list what the incremental mode compiled, and an unchanged function is in no list.
#[test]
fn the_incremental_mode_is_refused() -> Outcome {
    let folder = workspace(KINDS)?;
    let refused = check(&folder, "1")?;
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("set CARGO_INCREMENTAL=0"), "{said}");
    assert_eq!(list(&folder, "kinds")?, None);
    Ok(())
}

/// Break: write the list before the compiler has ended, and that of a crate that does not compile stands for it.
#[test]
fn a_crate_that_does_not_compile_leaves_its_list_as_it_was() -> Outcome {
    let folder = workspace(KINDS)?;
    assert!(check(&folder, "0")?.status.success());
    let before = list(&folder, "kinds")?.ok_or("no list of kinds")?;
    fs::write(folder.path().join("kinds/src/lib.rs"), "pub fn plain() -> u8 {}\n")?;
    let failed = check(&folder, "0")?;
    let said = String::from_utf8_lossy(&failed.stderr);
    assert!(said.contains("mismatched types"), "{said}");
    assert_eq!(list(&folder, "kinds")?.as_deref(), Some(before.as_str()));
    let left = fs::read_dir(folder.path().join("lists"))?.count();
    assert_eq!(left, 2, "a list for each crate and nothing else");
    Ok(())
}
