//! `.github/again.sh`, by which a release downloads: a command that failed is tried again, and not for ever.

use std::{
    fs,
    process::Command,
};

/// How a command ends that fails `fails` times before it works, and how often it was tried.
fn tried(fails: usize) -> (Option<i32>, usize) {
    let folder = tempfile::tempdir().expect("a folder");
    let tries = folder.path().join("tries");
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../.github/again.sh");
    // The pauses take no time.
    let done = Command::new("sh")
        .args(["-c", "sleep() { :; }; . \"$0\"", script])
        .args(["sh", "-c"])
        .arg(r#"echo >> "$0"; [ "$(wc -l < "$0")" -gt "$1" ] || exit 7"#)
        .arg(&tries)
        .arg(fails.to_string())
        .output()
        .expect("sh");
    let tries = fs::read_to_string(&tries).expect("a try").lines().count();
    (done.status.code(), tries)
}

#[test]
fn a_download_that_fails_is_tried_three_times() {
    assert_eq!(tried(0), (Some(0), 1));
    assert_eq!(tried(2), (Some(0), 3));
    assert_eq!(tried(3), (Some(7), 3));
}
