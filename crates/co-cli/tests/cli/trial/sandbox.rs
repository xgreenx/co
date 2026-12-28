//! A trial that somebody in a sandbox starts.

use super::*;

/// macOS starts no sandbox inside another one. Breaks: take the sandbox for there where its program lies; or let a trial
/// pass that left a step out.
#[test]
fn a_trial_inside_a_sandbox_names_the_step_it_left_out_and_does_not_pass() {
    let tried = Tried::open();
    tried.serves();

    let ran = Process::new(AROUND[0])
        .args(&AROUND[1..])
        .arg(tried.company.at("bin/co"))
        .args(["update", "try", "co"])
        .current_dir(tried.company.at("bin"))
        .env("HOME", tried.home.path())
        .output()
        .expect("the command");

    let said = String::from_utf8_lossy(&ran.stdout);
    let why = String::from_utf8_lossy(&ran.stderr);
    assert!(!ran.status.success(), "{said}{why}");
    assert!(!said.contains("passed its trial"), "{said}");
    assert!(why.contains("not tried: the records"), "{why}");
    assert!(why.contains("Each other step passed"), "{why}");
    assert!(why.contains("outside the lock"), "{why}");
}
