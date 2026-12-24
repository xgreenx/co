//! Runs lints and finders of copied and unused code over one commit, and prints what each found and took.

use std::process::Command;

#[test]
fn trial() {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/trial/trial.sh");
    let done = Command::new("timeout").args(["1380", "bash", script]).output().unwrap();
    panic!(
        "{}{}",
        String::from_utf8_lossy(&done.stdout),
        String::from_utf8_lossy(&done.stderr)
    );
}
