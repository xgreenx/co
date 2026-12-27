//! Each read of a setting reaches the process's listener.

use std::{
    fs,
    path::{
        Path,
        PathBuf,
    },
    sync::Mutex,
};

use co_core::{
    Acts,
    Build,
    Seen,
    Whole as _,
    listen,
};
use tempfile::TempDir;

/// What a read found, as the listener keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Heard {
    Text(Vec<u8>),
    Stands,
    Missing,
}

/// The reads the listener heard from the disk, in their order; one test at a time holds it.
static HEARD: Mutex<Vec<(PathBuf, Heard)>> = Mutex::new(Vec::new());

/// Hears a read from the disk.
fn hear(path: &Path, seen: Seen<'_>) {
    let heard = match seen {
        Seen::Text(text) => Heard::Text(text.to_vec()),
        Seen::Stands => Heard::Stands,
        Seen::Missing => Heard::Missing,
        Seen::Main(_) => return,
    };
    HEARD.lock().whole().push((path.to_owned(), heard));
}

/// One test at a time hears the process's reads.
static ALONE: Mutex<()> = Mutex::new(());

/// What was heard last of `path`.
fn heard(path: &Path) -> Option<Heard> {
    let heard = HEARD.lock().whole();
    let last = heard.iter().rev().find(|(read, _)| read == path);
    last.map(|(_, heard)| heard.clone())
}

/// Break: tell nothing in `Build::text`, and a setting read after the start leaves no trace.
#[test]
fn each_setting_read_is_heard_a_missing_one_and_a_late_one_too() {
    let alone = ALONE.lock().whole();
    listen(hear);
    let folder = TempDir::new().expect("a folder");
    let build = Build::at(folder.path().join("build"));
    fs::create_dir(build.path()).expect("build");
    fs::write(build.path().join("limits.toml"), "one").expect("the limits");

    build.text("limits.toml").expect("the limits");
    build.text("page.toml").expect_err("no page's settings");

    assert_eq!(
        heard(&build.path().join("limits.toml")),
        Some(Heard::Text(b"one".to_vec()))
    );
    assert_eq!(heard(&build.path().join("page.toml")), Some(Heard::Missing));
    fs::write(build.path().join("wake.toml"), "two").expect("the wake's servers");
    build.text("wake.toml").expect("the wake's servers");
    assert_eq!(
        heard(&build.path().join("wake.toml")),
        Some(Heard::Text(b"two".to_vec()))
    );
    drop(alone);
}

/// Break: tell nothing in `Acts::read` or `Acts::has_app`, and new acts start nobody anew.
#[test]
fn the_acts_and_whether_an_app_stands_are_heard() {
    let alone = ALONE.lock().whole();
    listen(hear);
    let folder = TempDir::new().expect("a folder");
    let acts = folder.path().join("acts");
    fs::create_dir(&acts).expect("the acts");
    fs::write(acts.join("acts.toml"), "").expect("the acts");

    let app = Acts::has_app(&acts, folder.path()).expect("whether an app stands");
    Acts::read(&acts, app).expect("the acts");

    assert_eq!(
        heard(&acts.join("acts.toml")),
        Some(Heard::Text(Vec::new()))
    );
    assert_eq!(heard(&acts.join("app.toml")), Some(Heard::Missing));
    drop(alone);
}
