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

/// Three branches on one value.
const CHAIN: &str =
    "if (k === 'a') go(1);\nif (k === 'b') go(2);\nif (k === 'c') go(3);\n";

/// A text that nests deep keeps no other file from being read. Break: end the process at it, or the reader with it.
#[test]
fn a_text_that_nests_deep_ends_no_caller() {
    let words = [env!("CARGO_BIN_EXE_co"), "free-functions"].map(str::to_owned);
    let reader = Reader(Arc::new(Program(words.to_vec())));
    let depth = 200_000;
    let deep = format!("const a = {}1{};", "(".repeat(depth), ")".repeat(depth));
    let files = [("deep.ts", deep.as_str()), ("next.ts", CHAIN)];
    let files = files.map(|(path, after)| Edited {
        path,
        before: None,
        after: Some(after),
    });
    let told = reader
        .added(
            &files,
            ["branches-on-one-value".parse().expect("a lint's name")].into(),
        )
        .expect("the change is read")
        .linted();
    let told = told.to_string();
    assert!(told.contains("- next.ts:1: 3 branches on `k`"), "{told}");
}

/// A change read from its reviewer's clone: the branches it adds are told, those that stood before are not. Break: read the
/// head's files alone.
#[test]
fn a_change_in_a_clone_tells_what_it_adds() {
    let folder = tempfile::tempdir().expect("a folder");
    let build = folder.path().join("build");
    fs::create_dir(&build).expect("a folder");
    fs::write(build.join("lints.toml"), "").expect("the settings");
    let clone = &folder.path().join("clone");
    repository(clone);
    let commit = |file: &str, text: &str| -> Sha {
        fs::write(clone.join(file), text).expect("a file");
        git(clone, &["add", file]);
        git(clone, &["commit", "-q", "-m", file]);
        let head = git(clone, &["rev-parse", "HEAD"]);
        head.trim().parse().expect("a commit")
    };
    let start = commit("old.ts", CHAIN);
    commit("old.ts", &[CHAIN, &CHAIN.replace("(k", "(kind")].concat());
    let head = commit("notes.md", CHAIN);
    let words = [env!("CARGO_BIN_EXE_co"), "free-functions"].map(str::to_owned);
    let reader = Reader(Arc::new(Program(words.to_vec())));
    let rules = LintRules::of(&Build::at(build)).expect("the settings");
    let paths = ["notes.md", "old.ts"].map(|path| (path, path));
    let repo = "acme/site".parse().expect("a repository");
    let told = Linter::read((&rules, &reader), (&repo, clone), (&start, &head), paths)
        .expect("the change is read");
    let told = told.to_string();
    assert!(told.contains("- old.ts:4: 3 branches on `kind`"), "{told}");
    assert!(
        !told.contains("branches on `k`") && !told.contains("notes.md"),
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
