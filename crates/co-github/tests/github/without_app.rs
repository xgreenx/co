//! Whose word a note is in a company whose settings leave out `[app]`. The settings are read once in a process, so a
//! copy of this test binary runs the child test with such settings beside it.

use std::{
    env,
    fs,
    process::Command,
};

use co_core::{
    At,
    company::{
        APP_LOGIN,
        APP_SINCE,
        BOT_LOGIN,
        OWNER_LOGIN,
    },
};
use co_fixtures::{
    Program as _,
    github::APP_LOGIN as TESTS_APP,
};
use co_github::{
    Login,
    Note,
};

/// The tests' settings: the sample's, whose `[app]` the copy leaves out.
const SETTINGS: &str = include_str!("../../../co-fixtures/build/company.toml");
/// The child test, by its path in this binary.
const CHILD: &str = "without_app::the_child_without_an_app";

/// A note of `author` at `at`, signed by an agent where `agent`.
fn note(author: &str, at: &str, agent: bool) -> Note {
    Note {
        author: Login::from(author),
        at: at.parse::<At>().expect("co's form of a time"),
        edited: None,
        url: "https://github.com/acme/tools/pull/114#note".into(),
        bot: false,
        says: true,
        agent,
        member: true,
        commit: false,
        text: "Merge it".into(),
    }
}

/// Without an App no login is the App's, and an unsigned note of the owner's login is the owner's own word whenever it
/// was written, while the same note signed by a member is the company's. Breaks: count an owner's note as ours where
/// no `since` is set, or take a login for the App's without one.
#[test]
fn without_an_app_the_owner_s_unsigned_note_is_the_owner_s() {
    let folder = tempfile::tempdir().expect("a folder");
    let program = folder.path().join("noapp");
    program
        .copy_of(&env::current_exe().expect("this test binary"))
        .expect("a copy of the tests");
    let (before, app) = SETTINGS
        .split_once("[app]\n")
        .expect("the settings hold [app]");
    let (_, after) = app.split_once("\n\n").expect("a line after [app]");
    let settings = format!("{before}{after}").replace("sample = true\n", "");
    fs::write(folder.path().join("noapp.toml"), settings).expect("its settings");

    let ran = Command::new(&program)
        .args([
            "--ignored",
            "--exact",
            CHILD,
            "--nocapture",
            "--test-threads=1",
        ])
        .output()
        .expect("the copy runs");

    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(
        ran.status.success() && said.contains("1 passed"),
        "{said}\n{}",
        String::from_utf8_lossy(&ran.stderr)
    );
}

/// The child that the case above runs with settings without `[app]`.
#[test]
#[ignore = "the child that a company without an App runs"]
fn the_child_without_an_app() {
    assert_eq!(
        (APP_LOGIN.get(), BOT_LOGIN.get(), APP_SINCE.get()),
        (None, None, None)
    );
    assert!(!Login::from(TESTS_APP).is_app());
    for at in ["2020-01-01T00:00:00+00:00", "2026-12-26T00:00:00+00:00"] {
        let unsigned = note(&OWNER_LOGIN, at, false);
        assert!(!unsigned.ours() && unsigned.asks(), "{at}");
        let signed = note(&OWNER_LOGIN, at, true);
        assert!(signed.ours() && !signed.asks(), "{at}");
    }
}
