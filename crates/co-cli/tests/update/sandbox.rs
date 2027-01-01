//! An update that somebody in a sandbox starts.

use super::*;

/// launchd loads no job for a program inside a sandbox, so one that is unloaded there stays down. The test starts itself
/// again inside one. Break: unload the job first, or only say that launchd refused.
#[test]
fn a_job_that_could_not_be_loaded_again_stays_loaded() {
    const WITHIN: &str = "CO_TEST_WITHIN";
    // Inside a profile that forbids nothing, macOS starts a second sandbox.
    const HOLDS: &str =
        r#"(version 1)(allow default)(deny file-write* (literal "/co-test"))"#;
    if env::var_os(WITHIN).is_none() {
        let ran = Command::new(co_core::SANDBOX)
            .args(["-p", HOLDS])
            .arg(env::current_exe().expect("this program"))
            .args([
                "--exact",
                "sandbox::a_job_that_could_not_be_loaded_again_stays_loaded",
                "--nocapture",
            ])
            .env(WITHIN, "1")
            .output()
            .expect("the sandbox");
        let said = String::from_utf8_lossy(&ran.stdout);
        let why = String::from_utf8_lossy(&ran.stderr);
        assert!(
            ran.status.success() && said.contains("1 passed"),
            "{said}{why}"
        );
        return;
    }
    let checkout = Checkout::open();
    let job = Job::Daemon.to_string();

    let ran = checkout.update(&[("LOADED", "1"), ("STALE", &job)]);

    let launches = checkout.launches();
    let daemon: Vec<&String> =
        launches.iter().filter(|line| line.contains(&job)).collect();
    assert_eq!(
        daemon,
        [&format!("print gui/{}/{job}", getuid().as_raw())],
        "nothing ends it"
    );
    assert!(ran.err.contains("outside the lock"), "{}", ran.err);
    assert_eq!(checkout.markers(), [".co-restart-daemon".to_owned()].into());
}
