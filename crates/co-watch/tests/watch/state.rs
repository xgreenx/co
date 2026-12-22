use std::fs;

use co_core::Home;
use co_session::session::SessionId;
use co_watch::state::{RunningWake, StateError, StateFile, WatchState};
use serde::{Deserialize, Serialize};

/// `woken.json` as the Python watcher writes it mid-wake: the fields another command reads, beside the watcher's own.
const WOKEN: &str = r#"{"woken": {"dev-12": ["M-1"]}, "resumed": {"dev-12": "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc2"},
"wakes": {"dev-12": {"unread": ["M-1", "M-2"], "claude": "0d6b2f1e-9c4a-4e1b-8f3a-2b7c9d1e5a60",
"cwd": "/work/dev-12", "pid": 4242, "started": 1765990000.5, "held": true},
"rel-1": {"unread": ["M-3"], "claude": "5a1c3e7f-2b4d-4c6e-8a0b-1d3f5e7a9c2b", "cwd": "/tmp/r"}},
"scheduled": {"process-contractor": "2026-12-08T06:45:00+00:00"}, "disk_told": false}"#;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Seen {
    told: Vec<String>,
}

impl Seen {
    fn of(told: &[&str]) -> Seen {
        Seen {
            told: told.iter().map(|t| (*t).to_owned()).collect(),
        }
    }
}

/// `test_the_watchers_state_is_replaced_whole`: a save that fails leaves the last state whole.
#[test]
fn a_save_that_fails_leaves_the_last_state_whole() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("woken.json");
    let mut file = StateFile::<Seen>::open(path.clone()).unwrap();
    assert!(file.save(&Seen::of(&["M-1"])).unwrap());
    let before = fs::read(&path).unwrap();
    let away = folder.path().with_extension("away");
    fs::rename(folder.path(), &away).unwrap();
    assert!(file.save(&Seen::of(&["M-1", "M-2"])).is_err());
    fs::rename(&away, folder.path()).unwrap();
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(
        StateFile::<Seen>::open(path.clone()).unwrap().state(),
        &Seen::of(&["M-1"])
    );
    assert!(
        file.save(&Seen::of(&["M-1", "M-2"])).unwrap(),
        "a failed save is tried again"
    );
    assert_eq!(
        StateFile::<Seen>::open(path).unwrap().state(),
        &Seen::of(&["M-1", "M-2"])
    );
}

#[test]
fn a_state_that_did_not_change_is_not_written() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("woken.json");
    let mut file = StateFile::<Seen>::open(path.clone()).unwrap();
    assert!(!file.save(&Seen::default()).unwrap());
    assert!(!path.exists());
    assert!(file.save(&Seen::of(&["M-1"])).unwrap());
    let written = fs::metadata(&path).unwrap().modified().unwrap();
    assert!(!file.save(&Seen::of(&["M-1"])).unwrap());
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), written);
}

#[test]
fn a_state_that_does_not_read_is_refused_by_its_path() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("woken.json");
    fs::write(&path, "{\"told\": 1}").unwrap();
    let refused = StateFile::<Seen>::open(path.clone()).unwrap_err();
    assert!(
        refused
            .to_string()
            .starts_with(&format!("the watcher's state {} does not read", path.display()))
    );
}

/// `_resumed()` and `_state()["wakes"]`: what another command reads of the watcher's state, past the fields it keeps
/// for itself.
#[test]
fn the_state_python_wrote_reads_its_resumed_sessions_and_running_wakes() {
    let home = tempfile::tempdir().unwrap();
    let home = Home::at(home.path());
    let file = WatchState::file(&home);
    assert_eq!(file, home.watcher().join("woken.json"));
    fs::create_dir_all(home.watcher()).unwrap();
    fs::write(&file, WOKEN).unwrap();
    let session = |id: &str| id.parse::<SessionId>().unwrap();
    let state = WatchState::read(&file).unwrap();
    assert_eq!(
        state.resumed.into_iter().collect::<Vec<_>>(),
        vec![("dev-12".to_owned(), session("0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc2"))]
    );
    assert_eq!(
        state.wakes.into_iter().collect::<Vec<_>>(),
        vec![
            (
                "dev-12".to_owned(),
                RunningWake {
                    unread: vec!["M-1".to_owned(), "M-2".to_owned()],
                    claude: Some(session("0d6b2f1e-9c4a-4e1b-8f3a-2b7c9d1e5a60")),
                    cwd: "/work/dev-12".into(),
                    held: true,
                }
            ),
            (
                "rel-1".to_owned(),
                RunningWake {
                    unread: vec!["M-3".to_owned()],
                    claude: Some(session("5a1c3e7f-2b4d-4c6e-8a0b-1d3f5e7a9c2b")),
                    cwd: "/tmp/r".into(),
                    held: false,
                }
            ),
        ]
    );
}

/// `_state()` reads a watcher that never ran as holding nothing.
#[test]
fn a_watcher_that_never_ran_reads_as_holding_nothing() {
    let home = tempfile::tempdir().unwrap();
    let state = WatchState::read(&WatchState::file(&Home::at(home.path()))).unwrap();
    assert_eq!(state, WatchState::default());
    assert!(state.resumed.is_empty() && state.wakes.is_empty());
}

/// `setdefault("resumed", {})` and `setdefault("wakes", {})`: a state an older watcher wrote, with neither, holds
/// nothing resumed and no wake.
#[test]
fn a_state_with_no_resumed_session_or_wake_holds_none() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("woken.json");
    fs::write(&file, r#"{"woken": {"dev-12": ["M-1"]}}"#).unwrap();
    assert_eq!(WatchState::read(&file).unwrap(), WatchState::default());
}

#[test]
fn a_state_of_another_shape_is_refused_by_its_path() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("woken.json");
    for text in [
        r#"{"resumed": {"dev-12": "../etc/passwd"}}"#,
        r#"{"wakes": {"dev-12": {"claude": "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc2"}}}"#,
        "[",
    ] {
        fs::write(&file, text).unwrap();
        let refused = WatchState::read(&file).unwrap_err();
        assert!(matches!(refused, StateError::Shape { .. }), "{text}: {refused:?}");
        assert!(refused.to_string().contains(&file.display().to_string()), "{refused}");
    }
}
