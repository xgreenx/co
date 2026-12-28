//! A program that a sandbox holds.

use super::*;

/// Break: ask only who runs above the process, and nobody does once its parents ended.
#[test]
fn a_program_that_a_sandbox_holds_starts_no_member_after_its_parents_ended() {
    let lab = Lab::open();
    let _serving = lab.serving_by_home();
    let co = env!("CARGO_BIN_EXE_co");
    let start = "(\"$0\" start developer --name cook-1 -- /usr/bin/true 2>&1 &)";
    let typed = lab.typed("local_cook-1", &[]);
    let done = Command::new("/usr/bin/sandbox-exec")
        .args([
            "-p",
            "(version 1)(allow default)",
            "/bin/sh",
            "-c",
            start,
            co,
        ])
        .envs(
            typed
                .get_envs()
                .filter_map(|(name, value)| Some((name, value?))),
        )
        .output()
        .unwrap_or_else(|e| panic!("{e}"));
    let said = String::from_utf8_lossy(&done.stdout);
    assert!(
        said.contains("a sandbox of macOS holds this program"),
        "{said}"
    );
}
