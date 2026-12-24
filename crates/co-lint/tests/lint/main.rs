//! co-lint's suite: which neighbouring parameters are told, and which stay quiet.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use co_lint::{Finding, Repository, RustFile};
use tempfile::TempDir;

/// Types for a member and a commit, each the value of its name eight times.
const TYPES: &str = "
pub struct Member(String);
pub struct Sha(String);
fn a(member: &Member, sha: &Sha) {}
fn b(member: &Member, sha: &Sha) {}
fn c(member: Option<&Member>, sha: Option<Sha>) {}
fn d(member: &Member, sha: &Sha) {}
fn e(member: &Member, sha: &Sha) {}
fn f(member: &Member, sha: &Sha) {}
struct G { member: Member, sha: Sha }
struct H { member: Member, sha: Sha }
";

/// What is told of `code` in a repository that has [`TYPES`] beside it, as `<line> <function> <first> <second>`.
fn told(code: &str) -> Vec<String> {
    let read = |path: &str, text: &str| RustFile::of(PathBuf::from(path), text).expect("a Rust file");
    let sources = [read("types.rs", TYPES), read("code.rs", code)];
    let places = Repository::of(&sources).places(&sources[1]);
    let line = |place: &co_lint::Place| {
        let found = match &place.finding {
            Finding::Swap { names, .. } => names.join(" "),
            Finding::Method { of } => format!("of {of}"),
            Finding::Methods { of } => format!("with others of {of}"),
        };
        format!("{} {} {found}", place.line, place.function)
    };
    places.iter().map(line).collect()
}

/// Breaks: compare no types; learn no name from its last word.
#[test]
fn neighbours_of_one_plain_type_with_two_types_elsewhere_are_told() {
    assert_eq!(told("fn passed(member: &str, sha: &str) {}"), ["1 passed member sha"]);
    assert_eq!(
        told("\nfn passed(old_sha: String, by_member: String) {}"),
        ["2 passed old_sha by_member"]
    );
    assert_eq!(
        told("struct S; impl S { fn passed(&self, n: u8, member: Option<&str>, sha: Option<&str>) {} }"),
        ["1 passed member sha"]
    );
}

/// Breaks: take each condition with a `not` in it for one of live code; tell a parameter that goes unused; tell two values of one type; tell two plain types that differ; tell a method of a foreign trait.
#[test]
fn what_no_type_would_tell_apart_stays_quiet() {
    for quiet in [
        "fn compare(sha: &str, head_sha: &str) {}",
        "fn passed(member: &str, sha: String) {}",
        "fn passed(member: &Member, sha: &Sha) {}",
        "fn passed(member: &str, count: usize, sha: &str) {}",
        "fn passed(member: &str, words: &str) {}",
        "fn passed(_member: &str, _sha: &str) {}",
        "impl Foreign for S { fn passed(member: &str, sha: &str) {} }",
        "#[cfg(test)] mod tests { fn passed(member: &str, sha: &str) {} }",
        "#[cfg(all(test, not(feature = \"slow\")))] mod checks { fn passed(member: &str, sha: &str) {} }",
        "#[cfg(any(test, feature = \"test-helpers\"))] fn passed(member: &str, sha: &str) {}",
    ] {
        assert_eq!(told(quiet), Vec::<String>::new(), "{quiet}");
    }
}

/// Breaks: take a type that is shown as a text for a plain value; tell a type of another repository that has the name of
/// one of ours; tell a method; tell a value that only wraps a text; tell one function of a type from another crate.
#[test]
fn a_free_function_with_an_object_first_is_told() {
    let read = |path: &str, text: &str| RustFile::of(PathBuf::from(path), text).expect("a Rust file");
    let told = |code: &str| {
        let types = "pub struct Run<'a> { of: &'a u8, ended: bool } pub struct Sha(String);";
        let sources = [read("low/src/run.rs", types), read("high/src/code.rs", code)];
        let places = Repository::of(&sources).places(&sources[1]);
        places
            .into_iter()
            .map(|place| (place.function, place.finding))
            .collect::<Vec<_>>()
    };
    let own = Finding::Method { of: "Own".to_owned() };
    assert_eq!(
        told("struct Own { n: u8, m: u8 } impl Display for Own {} fn a(own: &Own) {}"),
        [("a".to_owned(), own)]
    );
    let run = || Finding::Methods { of: "Run".to_owned() };
    assert_eq!(
        told("use the_low::{Run as Ran, Sha}; fn a(run: &Ran<'_>) {} fn b(run: &mut the_low::Run<'_>, n: u8) {}"),
        [("a".to_owned(), run()), ("b".to_owned(), run())]
    );
    for quiet in [
        "use low::Run; fn a(run: &Run<'_>) {}",
        "use low::Run; fn a(run: &Run<'_>) {} impl S { fn b(run: &Run<'_>) {} }",
        "use low::Sha; fn a(sha: &Sha) {} fn b(sha: &Sha) {}",
        "use foreign::Run; fn a(run: &Run<'_>) {} fn b(run: &Run<'_>) {}",
        "use foreign::Own; mod own { struct Own { n: u8, m: u8 } } fn a(own: &Own) {}",
    ] {
        assert_eq!(told(quiet), [], "{quiet}");
    }
}

/// Breaks: learn from a type that holds more than one value; take a name for known after two uses.
#[test]
fn a_name_is_known_by_what_most_of_its_values_are() {
    let seldom = "struct Role(String); struct A { role: Role } struct B { role: Role }";
    assert_eq!(
        told(&format!("{seldom} fn holds(member: &str, role: &str) {{}}")),
        [""; 0]
    );
    let known = format!("{seldom} struct C {{ role: Role }}");
    assert_eq!(
        told(&format!("{known} fn holds(member: &str, role: &str) {{}}")),
        ["1 holds member role"]
    );
    let whole = known.replace("Role(String);", "Role { name: String, rank: u8 }");
    assert_eq!(
        told(&format!("{whole} fn holds(member: &str, role: &str) {{}}")),
        [""; 0]
    );
}

/// Breaks: read a test folder; end at a file that is no whole Rust file.
#[test]
fn a_folder_is_read_without_its_tests_and_its_unfinished_files() {
    let folder = TempDir::new().expect("a folder");
    let write = |path: &str, text: &str| {
        let path = folder.path().join(path);
        fs::create_dir_all(path.parent().expect("a folder")).expect("the folder");
        fs::write(path, text).expect("the file");
    };
    write("src/lib.rs", TYPES);
    write("src/half.rs", "fn passed(member: &str,");
    write("tests/all.rs", "fn passed(member: &str, sha: &str) {}");
    write("target/made.rs", "fn passed(member: &str, sha: &str) {}");
    write(".hidden/made.rs", "fn passed(member: &str, sha: &str) {}");
    let sources = RustFile::under(folder.path()).expect("the folder reads");
    let paths: Vec<_> = sources.iter().map(|source| source.path.display().to_string()).collect();
    assert_eq!(paths, ["src/lib.rs"]);
}

/// Break: leave a file out that does not read.
#[test]
fn a_file_that_does_not_read_is_an_error() {
    let folder = TempDir::new().expect("a folder");
    symlink("nowhere", folder.path().join("lost.rs")).expect("a link to nothing");
    let error = RustFile::under(folder.path()).expect_err("it does not read");
    assert!(error.to_string().contains("lost.rs"), "{error}");
}

/// Break: leave the types out of the line.
#[test]
fn a_place_is_told_in_one_line() {
    let read = |path: &str, text: &str| RustFile::of(PathBuf::from(path), text).expect("a Rust file");
    let sources = [
        read("types.rs", TYPES),
        read("code.rs", "fn passed(member: &str, sha: &str) {}"),
    ];
    let places = Repository::of(&sources).places(&sources[1]);
    assert_eq!(
        places[0].to_string(),
        "`passed(member, sha: &str)`: a caller can swap the two and it compiles; elsewhere they are `Member` and `Sha`"
    );
}
