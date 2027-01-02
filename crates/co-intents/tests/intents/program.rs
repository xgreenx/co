//! `co-intents` as it is called, and the folder that it reads.

use super::{
    CASES,
    clippy,
    facts,
    lay,
    written,
    written_in,
};
use co_intents::CrateFacts;
use std::{
    fs,
    os::unix::fs::symlink,
    path::Path,
    process::Command,
};
use tempfile::TempDir;

/// A check with a yes at one place of `cases.rs`.
const FROM_PATH: &str = "check it\nfind call of Store::write\nwhere in from_path\n\
                         must arg path from call of Home::path";

/// How `co-intents` ends over `folder` with a check, and what it prints.
fn called(folder: &Path, check: &str) -> (Option<i32>, String, String) {
    called_with(&[], folder, check)
}

/// The same with these options.
fn called_with(
    options: &[&str],
    folder: &Path,
    check: &str,
) -> (Option<i32>, String, String) {
    let text = TempDir::new().expect("a folder");
    let file = text.path().join("checks");
    fs::write(&file, check).expect("the check");
    let output = Command::new(env!("CARGO_BIN_EXE_co-intents"))
        .args(options)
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
        [Some(0), Some(1), Some(3), Some(2), Some(2), Some(1)]
    );
}

#[test]
fn a_list_of_groups_is_read_from_a_file() {
    let folder = facts();
    let lists = TempDir::new().expect("a folder");
    let list = lists.path().join("groups");
    let list = list.to_str().expect("a path");
    let check = "check it\nfind made\nmust not in act\n";
    fs::write(list, "group made\nmake of Record\n").expect("the list");
    let called = |options: &[&str]| called_with(options, folder.path(), check);
    assert_eq!(called(&["--groups", list]).0, Some(0));
    assert_eq!(called(&[]).0, Some(2));
    fs::write(list, "made\n").expect("the list");
    let (code, _, err) = called(&["--groups", list]);
    assert_eq!(code, Some(2));
    assert!(
        err.starts_with(&format!("{list}: line 1, column 1: ")),
        "{err}"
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
    let source = TempDir::new().expect("a folder");
    let more = format!("{}\npub fn more() {{}}\n", include_str!("cases.rs"));
    fs::write(source.path().join("cases.rs"), more).expect("the code");
    let folder = facts();
    let twin = written_in(source.path(), "cases", "lib", &[]);
    fs::write(folder.path().join("twin.flow"), twin).expect("the facts");
    let (code, out, _) = called(folder.path(), FROM_PATH);
    assert_eq!(
        (code, out.contains("  0 no, 2 yes, ")),
        (Some(3), true),
        "{out}"
    );
}

/// Cargo builds a crate once more for a build script that uses it.
#[test]
fn a_crate_that_was_built_twice_counts_once() {
    let folder = facts();
    let once = called(folder.path(), FROM_PATH);
    lay(folder.path(), "twin.flow");
    assert_eq!(called(folder.path(), FROM_PATH), once);
    assert!(once.1.contains("  0 no, 1 yes, "), "{}", once.1);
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
        "/cases.flow: it holds facts of form 99, and this program reads form 10: have them made anew\n"
    );
}

/// A file that is no Rust breaks no build, and its words count as names that were not read. They are kept once for a package.
#[test]
fn a_broken_file_beside_a_crate_is_read_by_its_words() {
    let package = shop();
    the_library_alone_keeps_words(package.path(), package.path(), "");
}

/// The system names the folder that the compiler runs in without links, and cargo may name the package with them.
#[test]
fn a_package_behind_a_link_is_read_by_its_words() {
    let package = shop();
    let links = TempDir::new().expect("a folder");
    let link = links.path().join("link");
    symlink(package.path(), &link).expect("a link");
    the_library_alone_keeps_words(package.path(), &link, "");
}

/// Cargo names the files of such a member by the link.
#[test]
fn a_member_that_is_a_link_is_read_by_its_words() {
    let package = shop();
    let workspace = TempDir::new().expect("a folder");
    symlink(package.path(), workspace.path().join("member")).expect("a link");
    let links = TempDir::new().expect("a folder");
    let link = links.path().join("link");
    symlink(workspace.path(), &link).expect("a link");
    for named in [workspace.path(), &link] {
        let member = named.join("member");
        the_library_alone_keeps_words(workspace.path(), &member, "member/");
    }
}

/// Of a member outside the workspace's folder cargo starts the compiler in the member's own, and names its files whole.
#[test]
fn a_member_outside_its_workspace_is_read_by_its_words() {
    let package = shop();
    let links = TempDir::new().expect("a folder");
    let link = links.path().join("link");
    symlink(package.path(), &link).expect("a link");
    for named in [package.path(), &link] {
        let before = format!("{}/", named.display());
        the_library_alone_keeps_words(package.path(), named, &before);
    }
}

/// A package with a library, a program and a file that is no Rust.
fn shop() -> TempDir {
    let package = TempDir::new().expect("a folder");
    let source = package.path().join("src");
    fs::create_dir(&source).expect("a folder");
    let broken = "fn a() { let x = 1 let y = 0b12; act(); }";
    for (file, text) in [
        ("lib.rs", "pub fn act() {}\npub fn calls() { act(); }"),
        ("main.rs", "fn main() {}"),
        ("broken.rs", broken),
    ] {
        fs::write(source.join(file), text).expect("a file");
    }
    package
}

/// Compiles the shop in the folder `from`, as cargo does for a package that it calls `package` and whose files it names
/// with `before`, and looks for the words of the file that was not read.
fn the_library_alone_keeps_words(from: &Path, package: &Path, before: &str) {
    let facts = TempDir::new().expect("a folder");
    for (file, name, crate_type) in [
        ("src/lib.rs", "shop", "lib"),
        ("src/main.rs", "sells", "bin"),
    ] {
        let done = clippy()
            .arg(format!("{before}{file}"))
            .args(["--crate-name", name, "--crate-type", crate_type])
            .arg("--out-dir")
            .arg(facts.path())
            .current_dir(from)
            .env("CARGO_MANIFEST_DIR", package)
            .output()
            .expect("our clippy");
        let said = String::from_utf8_lossy(&done.stderr).into_owned();
        assert_eq!((done.status.success(), said.as_str()), (true, ""));
    }
    let read = CrateFacts::read(facts.path()).expect("the facts");
    let words =
        |krate: &CrateFacts| -> usize { krate.around().map(|one| one.words.len()).sum() };
    let kept: Vec<_> = read
        .iter()
        .map(|one| (one.name(), words(one) > 0))
        .collect();
    assert_eq!(kept, [("sells", false), ("shop", true)]);
    let check = "check it\nfind call of act\nmust in calls";
    let (code, out, _) = called(facts.path(), check);
    let unread = format!("`act` stands in {before}src/broken.rs, which was not read");
    assert_eq!((code, out.contains(&unread)), (Some(3), true), "{out}");
}

#[test]
fn what_was_not_read_is_listed_with_the_reason() {
    let folder = facts();
    let check = "check it\nfind make of Record\nmust not in act";
    let (_, out, _) = called_with(&["--not-read"], folder.path(), check);
    let (_, unread) = out.split_once("\n\n").expect("what was not read");
    let why = "for tests, measurements or examples";
    assert!(
        unread.contains(&format!("not read: cases.rs:3270-3273 tests, {why}\n")),
        "{unread}"
    );
    assert!(
        unread.contains("not read: cases.rs:3235-3235 There, needs #[cfg(windows)]\n"),
        "{unread}"
    );
}

/// What stands in a program has the same answers as in a library, though its paths say what it is.
#[test]
fn the_same_code_as_a_program_has_the_same_answers() {
    let program = TempDir::new().expect("a folder");
    fs::write(program.path().join("cases.flow"), written("cases", "bin"))
        .expect("the facts");
    for check in [
        "find call of Store::write\nmust arg path from call of Home::path",
        "find call of act\nmust not after call of checked",
        "find make of Path::Only\nmust arg 1 from call of Home::path",
        "find make of Path::Of\nmust arg by from call of Home::path",
        "find match on Kind\nmust names every case",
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
