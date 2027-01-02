//! `co-intents` as it is called, and the folder that it reads.

use super::{
    facts,
    lay,
};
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
        ],
        [Some(0), Some(1), Some(1), Some(2), Some(2)]
    );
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
    lay(folder.path(), "twin.json");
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

    fs::write(folder.path().join("a.json"), "{}").expect("a file");
    let (code, _, err) = called(folder.path(), check);
    assert_eq!(code, Some(2));
    assert!(
        err.starts_with(&format!("{shown}/a.json holds no facts: ")),
        "{err}"
    );
}
