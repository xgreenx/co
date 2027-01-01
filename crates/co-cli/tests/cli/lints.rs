//! The process in which the files of a change are parsed, as the daemon starts it.

use std::{
    fs,
    sync::{
        Arc,
        LazyLock,
    },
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
    Bounds,
    Edited,
    LintRules,
    Program,
    Reader,
};
use co_watch::lints::{
    Linter,
    Written,
};

/// A function that is large.
static LARGE: LazyLock<String> =
    LazyLock::new(|| format!("function f() {{\n{}}}\n", "  go();\n".repeat(201)));

/// A text that nests deep keeps no other file from being read. Break: end the process at it, or the reader with it.
#[test]
fn a_text_that_nests_deep_ends_no_caller() {
    let words = [env!("CARGO_BIN_EXE_co"), "free-functions"].map(str::to_owned);
    let reader = Reader(Arc::new(Program(words.to_vec())));
    let depth = 200_000;
    let deep = format!("const a = {}1{};", "(".repeat(depth), ")".repeat(depth));
    let files = [("deep.ts", deep.as_str()), ("next.ts", LARGE.as_str())];
    let files = files.map(|(path, after)| Edited {
        path,
        before: Some("function f() {}\n"),
        after: Some(after),
        below: &[],
    });
    let told = reader
        .added(
            &files,
            ["growing-function".parse().expect("a lint's name")].into(),
            Bounds::default(),
        )
        .expect("the change is read")
        .linted();
    let told = told.to_string();
    assert!(told.contains("- next.ts:1: `f`"), "{told}");
}

/// A change read from its reviewer's clone: a function that it makes large is told, one that was large before is not. Break: read
/// the head's files alone.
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
    let start = commit("old.ts", &format!("{}function next() {{}}\n", *LARGE));
    commit(
        "old.ts",
        &[&*LARGE, &*LARGE.replace("f()", "next()")].concat(),
    );
    let head = commit("notes.md", &LARGE);
    let words = [env!("CARGO_BIN_EXE_co"), "free-functions"].map(str::to_owned);
    let reader = Reader(Arc::new(Program(words.to_vec())));
    let rules = LintRules::of(&Build::at(build)).expect("the settings");
    let paths = ["notes.md", "old.ts"].map(|path| (path, path));
    let told = Linter::read(
        (&rules, &reader),
        clone,
        (&start, &head),
        (paths, &Written::default()),
    )
    .expect("the change is read");
    let told = told.to_string();
    assert!(told.contains("- old.ts:204: `next`"), "{told}");
    assert!(
        !told.contains("`f`") && !told.contains("notes.md"),
        "{told}"
    );
}
