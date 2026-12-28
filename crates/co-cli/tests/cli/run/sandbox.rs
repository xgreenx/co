//! A run that somebody in a sandbox adds.

use super::*;

/// A command that a test starts in a sandbox.
trait Sandboxed {
    /// It under the sandbox `profile`.
    fn in_sandbox(&self, profile: &str) -> Command;
}

impl Sandboxed for Command {
    fn in_sandbox(&self, profile: &str) -> Command {
        let mut command = Command::new("/usr/bin/sandbox-exec");
        command
            .args(["-p", profile])
            .arg(self.get_program())
            .args(self.get_args());
        command.env_clear();
        command.envs(
            self.get_envs()
                .filter_map(|(name, value)| Some((name, value?))),
        );
        command.current_dir(self.get_current_dir().expect("its folder"));
        command
    }
}

/// One that the other machine gave back stays under it too.
/// Break: start a run from a process that whoever adds one did not start.
#[test]
fn a_run_reads_no_file_that_the_sandbox_of_whoever_adds_it_closes() {
    let (_company, case) = Case::strange();
    let (closed, seen) = (case.path("closed"), case.path("seen"));
    fs::write(&closed, "a made-up word\n").expect("a file");
    let script = format!(
        "#!/bin/sh\ncat '{}' > '{}'\n",
        closed.display(),
        seen.display()
    );
    case.path("bin/cargo").script(&script).expect("a program");
    let real = fs::canonicalize(&closed).expect("its path");
    let profile =
        format!("(version 1)(allow default)(deny file-read* (literal {real:?}))");
    for (id, sandboxed, reads) in [(1, true, ""), (2, false, "a made-up word\n")] {
        let add =
            case.command(&case.path("clone"), "ada", &["add", "--", "cargo", "test"]);
        let mut add = if sandboxed {
            add.in_sandbox(&profile)
        } else {
            add
        };
        assert!(add.status().expect("co runs").success());
        case.ended(id);
        assert_eq!(
            fs::read_to_string(&seen).expect("it ran"),
            reads,
            "run {id}"
        );
    }
}

/// Breaks: queue it with `--mac` where a sandbox holds whoever adds it, as its run would be; or queue it nowhere.
#[test]
fn a_test_that_starts_a_sandbox_is_queued_outside_of_one_alone() {
    let (_company, case) = Case::with_a_door();
    let words = ["add", "--mac", "macos", "--", "cargo", "test", "stays_shut"];
    let add = || case.command(&case.path("clone"), "ada", &words);
    let held = add().in_sandbox("(version 1)(allow default)").output();
    let held = held.expect("co runs");
    let said = String::from_utf8_lossy(&held.stderr);
    assert!(!held.status.success(), "{said}");
    assert!(said.contains("co msg send manager"), "{said}");
    assert!(add().status().expect("co runs").success());
    case.ended(1);
}
