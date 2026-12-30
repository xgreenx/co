//! A run that somebody in a sandbox adds, and one that starts Apple's own tools.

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

/// Breaks: queue it with `--mac` where a sandbox holds whoever adds it, as its run would be; queue it nowhere; or queue it
/// for a member where another machine takes the rest.
#[test]
fn a_test_that_starts_a_sandbox_is_queued_outside_of_one_alone() {
    let (company, case) = Case::with_a_door();
    let words = ["add", "--mac", "macos", "--", "cargo", "test", "stays_shut"];
    let add = || case.command(&case.path("clone"), "ada", &words);
    let refused = |mut add: Command, why: &str| {
        let ran = add.output().expect("co runs");
        let said = String::from_utf8_lossy(&ran.stderr);
        assert!(!ran.status.success(), "{said}");
        assert!(said.contains(why), "{said}");
        assert!(said.contains("co msg send manager"), "{said}");
    };
    let held = || add().in_sandbox("(version 1)(allow default)");
    for add in [held(), add()] {
        refused(add, "what cannot run on Linux is the chef's");
    }

    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let machine = "machine = \"work/other\"\n";
    assert!(settings.contains(machine), "{settings}");
    fs::write(&lanes, settings.replacen(machine, "", 1)).expect("the settings");
    refused(held(), "a test of it starts a sandbox");
    assert!(add().status().expect("co runs").success());
    case.ended(1);
}

/// Break: take a command that a sandbox holds for one typed in a terminal.
#[test]
fn a_commits_test_that_a_sandbox_holds_is_not_the_managers() {
    let (_company, case) = Case::copied("");
    let commit = case.path("clone").commit_all("a change");
    let commit = commit.trim();
    let words = [
        "add", "--mac", "macos", "--commit", commit, "--", "cargo", "test", "a_name",
    ];
    let held = case
        .typing(&words)
        .in_sandbox("(version 1)(allow default)")
        .output()
        .expect("co runs");
    let said = String::from_utf8_lossy(&held.stderr);
    assert!(!held.status.success(), "{said}");
    assert!(said.contains("run inside a Claude Code session"), "{said}");
}

/// Break: take the test of a commit from the manager's session where a sandbox holds it.
#[test]
fn a_commits_test_is_refused_to_the_managers_session_in_a_sandbox() {
    let (_company, case, commit) = Case::with_a_commit();
    let words = Case::of_commit(&commit);
    let held = case
        .command(&case.path("clone"), "manager", &words)
        .in_sandbox("(version 1)(allow default)")
        .output()
        .expect("co runs");
    let said = String::from_utf8_lossy(&held.stderr);
    assert!(!held.status.success(), "{said}");
    assert!(
        said.contains("what cannot run on Linux is the chef's"),
        "{said}"
    );
}

/// Breaks: leave the folder of Apple's compilers off the PATH, or the variable that has them asked for anew.
#[test]
fn a_run_of_a_commit_starts_the_tools_of_the_developer_folder() {
    let script = "command -v cc >> \"$HOME/journal\"\n\
                  for cc in cc /usr/bin/cc; do xcrun_verbose=1 $cc --version >> \"$HOME/journal\" 2>&1; done";
    let (company, case) = Case::copied(script);
    let commit = case.path("clone").commit_all("a change");
    let programs = case.path(".cargo/bin");
    fs::create_dir_all(&programs).expect("a folder");
    fs::copy(case.path("bin/cargo"), programs.join("cargo")).expect("a program");
    // This cargo is a program of its own, none of rustup's, so it has no copy.
    fs::remove_file(programs.join("rustup")).expect("removed");
    let table = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = []\nkept = [\"~/.cargo/bin\"]\n";
    fs::write(company.at("build/shell.toml"), table).expect("the table");
    let test = [
        "--mac", "macos", "--", "cargo", "test", "-p", "engine", "a_name",
    ];
    case.passes(
        "ada",
        &[&["add", "--commit", commit.trim()], &test[..]].concat(),
    );
    case.passed(1);
    let journal = case.journal();
    assert!(!journal.starts_with("/usr/bin/"), "{journal}");
    assert_eq!(journal.matches("Target: ").count(), 2, "{journal}");
    assert!(journal.contains("xcodebuild -find"), "{journal}");
}
