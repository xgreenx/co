//! A trial whose last step starts a sandbox, or that somebody in one starts.

use super::*;

/// macOS starts no sandbox inside another one. Breaks: take the sandbox for there where its program lies; or let a trial
/// pass that left a step out.
#[cfg(target_os = "macos")]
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

/// The name of the program that serves is a link, and its settings lie beside what it leads to. Breaks: look for them
/// beside the link; or pass where the version before left nothing.
#[cfg(target_os = "macos")]
#[test]
fn a_trial_reads_the_records_of_the_version_that_serves() {
    let tried = Tried::open();
    tried.serves();

    let trial = Trial::at(Home::at(tried.home.path()), &tried.company.at(""));
    let passed = trial
        .run(&tried.company.at("bin/co"))
        .map_err(|why| why.to_string());

    assert!(
        matches!(passed, Ok(Passed::Read { records, .. }) if records > 3),
        "{passed:?}"
    );
    assert!(!tried.folder().exists());
}

/// Break: lay the version that serves without its settings.
#[test]
fn the_version_that_serves_passes_this_build() {
    let tried = Tried::open();

    let (said, passed) = tried.tried_by(env!("CARGO_BIN_EXE_co").as_ref());

    assert!(
        passed && said.contains("/bin/co passed its trial"),
        "{said}"
    );
}

/// The program that does wrong is a script. The sandbox of the records' step starts no shell, so on macOS that step is left
/// out, as inside another sandbox. Break: take the exit of the version that serves for a pass.
#[test]
fn the_version_that_serves_fails_a_program_at_the_step_it_does_wrong() {
    let tried = Tried::faulty("verdict", "exit 0");

    let (said, passed) = tried.tried_under(&AROUND, env!("CARGO_BIN_EXE_co").as_ref());

    assert!(!passed && said.contains("verdict: "), "{said}");
}
