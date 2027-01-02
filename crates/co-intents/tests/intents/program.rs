//! `co-intents` as it is called, and the folder that it reads.

use super::{
    CASES,
    facts,
    lay,
    written,
};
use co_intents::CrateFacts;
use std::{
    fs,
    path::Path,
    process::Command,
};
use tempfile::TempDir;

/// How `co-intents` ends over `folder` with a check, and what it prints.
fn called(folder: &Path, check: &str) -> (Option<i32>, String, String) {
    let text = TempDir::new().expect("a folder");
    let file = text.path().join("checks");
    fs::write(&file, check).expect("the check");
    let output = Command::new(env!("CARGO_BIN_EXE_co-intents"))
        .arg(folder)
        .arg(&file)
        .output()
        .expect("co-intents");
    (
        output.status.code(),
        String::from_utf8(output.stdout).expect("text"),
        String::from_utf8(output.stderr).expect("text"),
    )
}

#[test]
fn the_exit_code_tells_whether_all_hold() {
    let folder = facts();
    let code = |must: &str| {
        let check = format!("check it\nfind make of Record\n{must}");
        called(folder.path(), &check).0
    };
    assert_eq!(
        [
            code("must not in act"),
            code("must in act"),
            code("where in act\nmust in act"),
            code("must in nothing"),
            code("must"),
            code(
                "must in directly\ncheck other\nfind call of Word::from_str\nmust in directly"
            ),
        ],
        [Some(0), Some(1), Some(1), Some(2), Some(2), Some(1)]
    );
}

/// Nothing was asked, so nothing holds.
#[test]
fn a_file_without_a_check_is_refused() {
    let folder = facts();
    for text in ["", "# of the store\n"] {
        let (code, out, err) = called(folder.path(), text);
        assert_eq!((code, out.as_str()), (Some(2), ""));
        assert!(err.ends_with(" holds no check\n"), "{err}");
    }
}

#[test]
fn the_same_check_has_the_same_answer() {
    let folder = facts();
    let check =
        "check it\nfind call of Store::write\nmust arg path from call of Home::path";
    assert_eq!(called(folder.path(), check), called(folder.path(), check));
}

/// A library and its program have one name, so a path may have two bodies: each is a place, and no way through one of
/// them is taken for the other's.
#[test]
fn two_bodies_with_one_path_both_count() {
    let folder = facts();
    lay(folder.path(), "twin.flow");
    let check = "check it\nfind call of Store::write\nwhere in from_path\n\
                 must arg path from call of Home::path";
    let (code, out, _) = called(folder.path(), check);
    assert_eq!(
        (code, out.matches("  holds ").count()),
        (Some(0), 2),
        "{out}"
    );
}

#[test]
fn a_folder_without_facts_is_refused() {
    let folder = TempDir::new().expect("a folder");
    let check = "check it\nfind make of Record\nmust in act";
    let shown = folder.path().display().to_string();
    let empty = (
        Some(2),
        String::new(),
        format!("{shown} holds no file of facts\n"),
    );
    assert_eq!(called(folder.path(), check), empty);

    fs::write(folder.path().join("a.flow"), "").expect("a file");
    let (code, _, err) = called(folder.path(), check);
    assert_eq!(code, Some(2));
    assert!(
        err.starts_with(&format!("{shown}/a.flow: it holds no facts: ")),
        "{err}"
    );
}

/// What `co-intents` says of facts whose bytes `change` has changed.
fn refused(change: impl FnOnce(&mut Vec<u8>)) -> String {
    let folder = facts();
    let file = folder.path().join("cases.flow");
    let mut bytes = fs::read(&file).expect("the facts");
    change(&mut bytes);
    fs::write(&file, bytes).expect("the facts");
    let check = "check it\nfind make of Record\nmust in act";
    let (code, out, err) = called(folder.path(), check);
    assert_eq!((code, out.as_str()), (Some(2), ""));
    err.replace(&folder.path().display().to_string(), "")
}

#[test]
fn damaged_facts_are_refused() {
    let err = refused(|bytes| {
        let last = bytes.last_mut().expect("a byte");
        *last = !*last;
    });
    assert_eq!(err, "/cases.flow: it is damaged: have it made anew\n");
}

#[test]
fn facts_of_another_form_are_refused() {
    let err = refused(|bytes| bytes[0] = 99);
    assert_eq!(
        err,
        "/cases.flow: it holds facts of form 99, and this program reads form 6: have them made anew\n"
    );
}

#[test]
fn what_was_not_seen_is_named_with_the_reason() {
    let folder = facts();
    let check = "check it\nfind make of Record\nmust not in act";
    let (_, out, _) = called(folder.path(), check);
    let (_, unseen) = out.split_once("not seen:\n").expect("what was not seen");
    assert_eq!(
        unseen,
        "\x20 for tests, measurements or examples: 1 places\n\
         \x20   cases.rs:3270-3273 tests\n\
         \x20 needs #[cfg(windows)]: 6 places\n\
         \x20   cases.rs:3235-3235 There\n\
         \x20   cases.rs:3241-3241 there\n\
         \x20   cases.rs:3244-3244\n\
         \x20   and 3 more\n\
         \x20 a macro's call with a `cfg`, not looked into: 1 places\n\
         \x20   cases.rs:3227-3230 only\n"
    );
}

/// What stands in a program has the same answers as in a library, though its paths say what it is.
#[test]
fn the_same_code_as_a_program_has_the_same_answers() {
    let program = TempDir::new().expect("a folder");
    fs::write(program.path().join("cases.flow"), written("bin")).expect("the facts");
    for check in [
        "find call of Store::write\nmust arg path from call of Home::path",
        "find call of act\nmust not after call of checked",
        "find make of Path::Only\nmust arg 1 from call of Home::path",
        "find make of Path::Of\nmust field by from call of Home::path",
        "find match on Kind\nmust names every variant",
    ] {
        let check = format!("check it\n{check}");
        let places = |folder: &Path| {
            let (code, out, _) = called(folder, &check);
            (code, out)
        };
        assert_eq!(places(program.path()), places(facts().path()));
    }
}

/// Only async functions of the cases branch by it, which are read before all others.
#[test]
fn another_crates_enum_that_async_code_branches_by_is_known() {
    let facts = CrateFacts::of(CASES.clone()).expect("the facts");
    let poll = facts.types().find(|of| of.path == "core::task::poll::Poll");
    let names = poll.map(|of| of.variants.iter().map(|one| one.name).collect());
    assert_eq!(names, Some(vec!["Ready", "Pending"]));
}
