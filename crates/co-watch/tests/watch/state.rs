use std::fs;

use co_watch::state::StateFile;
use serde::{Deserialize, Serialize};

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
    let path = folder.path().join("state.json");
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
    let path = folder.path().join("state.json");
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
    let path = folder.path().join("state.json");
    fs::write(&path, "{\"told\": 1}").unwrap();
    let refused = StateFile::<Seen>::open(path.clone()).unwrap_err();
    assert!(
        refused
            .to_string()
            .starts_with(&format!("the watcher's state {} does not read", path.display()))
    );
}
