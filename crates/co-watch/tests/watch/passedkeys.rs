//! The duty over settings that wait for a later version: whom it tells, and how often.

use std::{
    collections::BTreeSet,
    fs,
};

use co_core::{
    Build,
    MANAGER,
    SettingsReader,
    TEAM_LEAD,
};
use co_watch::{
    duty::Duty as _,
    passedkeys::PassedKeys,
};
use jiff::Timestamp;
use tempfile::TempDir;

/// Breaks: keep nothing of what was told, and each pass tells it again; forget the keys of a file that does not read,
/// and they are told twice; stop at such a file, and the next one's keys are never told; or follow nothing, and a key waits
/// for the clock.
#[test]
fn the_leads_hear_once_of_each_key_that_the_serving_version_passes_over() {
    let folder = TempDir::new().expect("a folder");
    let write = |file: &str, text: &str| {
        fs::write(folder.path().join(file), text).expect("the file")
    };
    let waits = "next = true\n[newer]\nnext = 2026-02-01T12:00:00Z\n";
    let mut duty = PassedKeys {
        build: Build::at(folder.path()),
        files: vec!["routing.toml", "shell.toml", "wake.toml"],
        reader: SettingsReader {
            built_from: Some("2026-01-31T12:00:00Z".parse().expect("a time")),
        },
    };
    assert_eq!(
        duty.follows(),
        [folder.path()],
        "a change of a file brings the pass"
    );
    let mut told = BTreeSet::new();
    let mut pass = || duty.pass(&mut told, Timestamp::UNIX_EPOCH).expect("a pass");

    write("routing.toml", waits);
    let tells = pass();
    let to: Vec<&str> = tells.iter().map(|tell| tell.address.as_str()).collect();
    assert_eq!(to, [MANAGER, TEAM_LEAD]);
    assert!(
        tells
            .iter()
            .all(|tell| tell.text.contains("`build/routing.toml`: `next`"))
    );
    assert_eq!(pass(), []);

    write("routing.toml", "no = [toml");
    write("shell.toml", waits);
    let tells = pass();
    assert!(
        tells
            .iter()
            .all(|tell| tell.text.contains("shell") && !tell.text.contains("routing"))
    );
    assert_eq!(tells.len(), 2);
    write("routing.toml", waits);
    assert_eq!(pass(), []);

    write("routing.toml", "next = true");
    assert_eq!(pass(), []);
    write("routing.toml", waits);
    assert_eq!(pass().len(), 2, "it waits anew");
}
