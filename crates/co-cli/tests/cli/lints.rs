//! The process in which the files of a change are parsed, as the daemon starts it.

use std::{
    fs,
    sync::Arc,
};

use co_core::{
    Build,
    Sha,
};
use co_fixtures::store::{
    git,
    repository,
};
use co_lints::{
    Edited,
    LintRules,
    Program,
    Reader,
};
use co_watch::lints::Linter;

/// A text that nests deep enough to end the process that parses it ends that one alone. Break: parse in the caller's.
#[test]
fn a_text_that_nests_too_deep_ends_no_caller() {
    let words = [env!("CARGO_BIN_EXE_co"), "free-functions"].map(str::to_owned);
    let reader = Reader(Arc::new(Program(words.to_vec())));
    let depth = 200_000;
    let deep = format!("fn a() {{ {}1{}; }}", "(".repeat(depth), ")".repeat(depth));
    let files = [
        ("deep.rs", deep.as_str()),
        ("next.rs", "fn next(row: &Row) {}"),
    ];
    let files = files.map(|(path, after)| Edited {
        path,
        before: None,
        after: Some(after),
    });
    let told = reader
        .added(
            &files,
            ["free-function".parse().expect("a lint's name")].into(),
        )
        .expect("the change is read")
        .linted();
    let told = told.to_string();
    assert!(
        told.contains("- next.rs:1: fn next belongs on Row: "),
        "{told}"
    );
    assert!(told.contains("- deep.rs does not read, "), "{told}");
}

/// A stranger's change read from its reviewer's clone: the free function it adds is told, one that stood before is not,
/// and a file that ends the parsing process is said not to read while the others are read all the same. Break: read the
/// head's files alone, or parse in the caller's process.
#[test]
fn a_change_in_a_clone_tells_what_it_adds_and_what_did_not_read() {
    let folder = tempfile::tempdir().expect("a folder");
    let clone = &folder.path().join("clone");
    repository(clone);
    fs::write(clone.join("old.rs"), "fn old(row: &Row) {}\n").expect("a file");
    git(clone, &["add", "old.rs"]);
    git(clone, &["commit", "-q", "-m", "base"]);
    let start: Sha = git(clone, &["rev-parse", "HEAD"])
        .trim()
        .parse()
        .expect("a commit");
    let depth = 200_000;
    let deep = format!("fn a() {{ {}1{}; }}", "(".repeat(depth), ")".repeat(depth));
    fs::write(clone.join("deep.rs"), deep).expect("a file");
    fs::write(
        clone.join("old.rs"),
        "fn old(row: &Row) {}\nfn next(row: &Row) {}\n",
    )
    .expect("a file");
    fs::write(clone.join("notes.md"), "fn md(row: &Row) {}\n").expect("a file");
    git(clone, &["add", "deep.rs", "old.rs", "notes.md"]);
    git(clone, &["commit", "-q", "-m", "head"]);
    let head: Sha = git(clone, &["rev-parse", "HEAD"])
        .trim()
        .parse()
        .expect("a commit");
    let words = [env!("CARGO_BIN_EXE_co"), "free-functions"].map(str::to_owned);
    let reader = Reader(Arc::new(Program(words.to_vec())));
    let rules = LintRules::of(&Build::compiled()).expect("the settings");
    let paths = ["deep.rs", "notes.md", "old.rs"].map(|path| (path, path));
    let repo = "acme/site".parse().expect("a repository");
    let told = Linter::read((&rules, &reader), (&repo, clone), (&start, &head), paths)
        .expect("the change is read");
    let told = told.to_string();
    assert!(
        told.contains("- old.rs:2: fn next belongs on Row: "),
        "{told}"
    );
    assert!(told.contains("- deep.rs does not read, "), "{told}");
    assert!(
        !told.contains("fn old ") && !told.contains("notes.md"),
        "{told}"
    );
}

/// A lint that the settings give nothing to look with says so, and counts as one that looked. Break: leave it out of
/// those that looked, and an approve waits for it for ever.
#[test]
fn a_lint_without_its_settings_holds_up_no_approve() {
    let folder = tempfile::tempdir().expect("a folder");
    let build = folder.path().join("build");
    fs::create_dir(&build).expect("a folder");
    let settings = "asked = true\n[lint.unused-code]\nmode = \"ask\"\n";
    fs::write(build.join("lints.toml"), settings).expect("the settings");
    let clone = &folder.path().join("clone");
    repository(clone);
    let commit = |file: &str| -> Sha {
        fs::write(clone.join(file), "export const lamp = 1;\n").expect("a file");
        git(clone, &["add", file]);
        git(clone, &["commit", "-q", "-m", file]);
        let head = git(clone, &["rev-parse", "HEAD"]);
        head.trim().parse().expect("a commit")
    };
    let (start, head) = (commit("a.ts"), commit("b.ts"));
    let words = [env!("CARGO_BIN_EXE_co"), "free-functions"].map(str::to_owned);
    let reader = Reader(Arc::new(Program(words.to_vec())));
    let rules = LintRules::of(&Build::at(build)).expect("the settings");
    let repo = "acme/site".parse().expect("a repository");
    let sides = [("b.ts", "b.ts")];
    let told = Linter::read((&rules, &reader), (&repo, clone), (&start, &head), sides)
        .expect("the change is read");
    assert!(
        rules
            .unlooked(&told.read)
            .iter()
            .all(|lint| lint.name != "unused-code"),
        "{:?}",
        told.read
    );
    let told = told.to_string();
    assert!(
        told.contains("names no file where a program of acme/site starts"),
        "{told}"
    );
}
