//! The settings a job reads are written down as it reads them.

use std::fs;
use std::path::Path;
use std::sync::Mutex;

use co_core::{Acts, Build, Found, Noted, Whole as _};
use tempfile::TempDir;

/// The notes belong to the process: one test at a time begins them.
static NOTES: Mutex<()> = Mutex::new(());

/// What the notes in `file` hold of the disk.
fn noted(file: &Path, path: &Path) -> Option<Found> {
    Noted::of(file).expect("the notes").disk.get(path).cloned()
}

/// Break: note nothing in `Build::text`, and a setting read after the start leaves no trace.
#[test]
fn each_setting_read_is_written_down_a_missing_one_and_a_late_one_too() {
    let alone = NOTES.lock().whole();
    let folder = TempDir::new().expect("a folder");
    let file = folder.path().join("notes");
    let build = Build::at(folder.path().join("build"));
    fs::create_dir(build.path()).expect("build");
    fs::write(build.path().join("limits.toml"), "one").expect("the limits");
    Noted::begin(file.clone()).expect("the notes begin");

    build.text("limits.toml").expect("the limits");
    build.text("page.toml").expect_err("no page's settings");

    assert_eq!(
        noted(&file, &build.path().join("limits.toml")),
        Some(Found::text("one"))
    );
    assert_eq!(noted(&file, &build.path().join("page.toml")), Some(Found::Missing));
    fs::write(build.path().join("wake.toml"), "two").expect("the wake's servers");
    build.text("wake.toml").expect("the wake's servers");
    assert_eq!(noted(&file, &build.path().join("wake.toml")), Some(Found::text("two")));
    drop(alone);
}

/// Break: note nothing in `Acts::read` or `Acts::has_app`, and new acts start nobody anew.
#[test]
fn the_acts_and_whether_an_app_stands_are_written_down() {
    let alone = NOTES.lock().whole();
    let folder = TempDir::new().expect("a folder");
    let file = folder.path().join("notes");
    let acts = folder.path().join("acts");
    fs::create_dir(&acts).expect("the acts");
    fs::write(acts.join("acts.toml"), "").expect("the acts");
    Noted::begin(file.clone()).expect("the notes begin");

    let app = Acts::has_app(&acts, folder.path()).expect("whether an app stands");
    Acts::read(&acts, app).expect("the acts");

    assert_eq!(noted(&file, &acts.join("acts.toml")), Some(Found::text("")));
    assert_eq!(noted(&file, &acts.join("app.toml")), Some(Found::Missing));
    drop(alone);
}
