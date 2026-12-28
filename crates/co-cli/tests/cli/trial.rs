//! The trial of a program on a store of its own: this build passes it, and a build that does one thing wrong fails at the
//! step that does it.

use std::{
    fs,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    process::Command as Process,
};

#[cfg(target_os = "macos")]
use co_cli::cmd::update::trial::Passed;
use co_cli::cmd::update::trial::{
    GITHUB,
    Trial,
    Tries as _,
};
use co_core::Home;
#[cfg(target_os = "macos")]
use co_core::SANDBOX;
use co_fixtures::{
    Program as _,
    github::Repo as _,
    renamed::Renamed,
};
use co_sys::FileLock;
use tempfile::TempDir;

use crate::ran::short_home;

/// Starts a program in a sandbox that lets `ps` go, which the trial's member needs and no sandbox starts otherwise.
#[cfg(target_os = "macos")]
const AROUND: [&str; 3] = [
    SANDBOX,
    "-p",
    r#"(version 1)(allow default)(allow process-exec* (with no-sandbox) (literal "/bin/ps"))"#,
];
/// Only macOS has a sandbox.
#[cfg(not(target_os = "macos"))]
const AROUND: [&str; 0] = [];

/// A company whose program is tried, and the home of the trial.
struct Tried {
    company: Renamed,
    home: TempDir,
}

impl Tried {
    /// One whose program is this build.
    fn open() -> Tried {
        let company =
            Renamed::serving(env!("CARGO_BIN_EXE_co").as_ref()).expect("a company");
        Tried {
            company,
            home: short_home(),
        }
    }

    /// One whose program is this build, but for the calls that begin with `call`: they run `instead`.
    fn faulty(call: &str, instead: &str) -> Tried {
        Tried::other(&[(call, instead)])
    }

    /// The same for each of `calls`; `real` in one is this build.
    fn other(calls: &[(&str, &str)]) -> Tried {
        let tried = Tried::open();
        let at = |name: &str| tried.company.at(name);
        fs::create_dir(at("bin/real")).expect("a folder");
        // A program reads the tables beside its folder.
        symlink(at("build"), at("bin/build")).expect("the tables");
        fs::rename(at("bin/co"), at("bin/real/co")).expect("the program");
        // The daemon knows a member's session by a program of this name.
        fs::hard_link(at("bin/real/co"), at("bin/real/claude"))
            .expect("the member's program");
        for name in ["co", "claude"] {
            fs::copy(at("bin/co.toml"), at(&format!("bin/real/{name}.toml")))
                .expect("its settings");
        }
        let cases: String = calls
            .iter()
            .map(|(call, instead)| format!("\"{call}\"*) {instead} ;;\n"))
            .collect();
        let script = format!(
            "#!/bin/sh\nreal() {{ \"${{0%/*}}/real/${{0##*/}}\" \"$@\"; }}\ncase \"$*\" in\n\
             {cases}*) exec \"${{0%/*}}/real/${{0##*/}}\" \"$@\" ;;\nesac\n"
        );
        at("bin/co").script(&script).expect("the wrong program");
        tried
    }

    /// Has this build serve the company.
    #[cfg(target_os = "macos")]
    fn serves(&self) {
        self.company
            .serves(env!("CARGO_BIN_EXE_co").as_ref())
            .expect("the version that serves");
    }

    /// The version that serves, `serving`, tries the company's program by its own trial: what it said, and whether it
    /// passed.
    fn tried_by(&self, serving: &Path) -> (String, bool) {
        self.tried_under(&[], serving)
    }

    /// As [`Tried::tried_by`], started by `lead`.
    fn tried_under(&self, lead: &[&str], serving: &Path) -> (String, bool) {
        self.company
            .serves(serving)
            .expect("the version that serves");
        let tried = self
            .company
            .tried_by_serving(lead, self.home.path())
            .expect("the trial");
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&tried.stdout),
            String::from_utf8_lossy(&tried.stderr)
        );
        (said, tried.status.success())
    }

    /// Tries it: why it failed.
    fn run(&self) -> Result<(), String> {
        self.run_with(None)
    }

    /// Tries it while `github` answers for GitHub, where named: why it failed.
    fn run_with(&self, github: Option<&str>) -> Result<(), String> {
        let trial = Trial {
            home: Home::at(self.home.path()),
            github: github.map(str::to_owned),
            before: self.company.at("bin/co-current"),
        };
        let passed = trial.run(&self.company.at("bin/co"));
        passed.map(drop).map_err(|e| e.to_string())
    }

    fn folder(&self) -> PathBuf {
        self.home.path().join(".cache/co-trial")
    }
}

/// Breaks: leave the folder of a trial that passed; try the program that runs the command in place of the one it names.
#[test]
fn this_build_passes_its_trial_and_nothing_of_it_stays() {
    let tried = Tried::open();
    let program = tried.company.at("bin/co");
    let command = |named: &str| {
        Process::new(&program)
            .args(["update", "try", named])
            .current_dir(tried.company.at("bin"))
            .env("HOME", tried.home.path())
            .output()
            .expect("the command")
    };

    let ran = command("co");
    let said = String::from_utf8_lossy(&ran.stdout);
    let why = String::from_utf8_lossy(&ran.stderr);
    assert!(
        said.ends_with(
            "/bin/co passed its trial and read no record, for no version serves here\n"
        ),
        "{said}{why}"
    );
    assert!(!tried.folder().exists());
    assert!(
        !tried.company.at("bin/claude").exists()
            && !tried.company.at("bin/claude.toml").exists()
    );

    assert!(!command("another").status.success());
}

/// Break: leave open which feature the trial's row builds, and no version passes in a company that asks about it.
#[test]
fn a_company_that_asks_for_the_feature_of_a_row_tries_a_version() {
    let tried = Tried::open();
    let settings = tried.company.at("build/questions.toml");
    let asks = "\n[points]\nbefore = \"Do you build it as the owner asked?\"\n[points.question]\nname = \"as-asked\"\n\
                text = \"Is it built as the owner asked?\"\ncard = \"cards/developer.md:4\"\n";
    let held = fs::read_to_string(&settings).expect("its settings");
    fs::write(&settings, held + asks).expect("its settings");
    assert_eq!(tried.run(), Ok(()));
}

/// Break: open the trial's request on origin's main, which nothing here has.
#[test]
fn a_company_without_a_remote_tries_a_version() {
    let tried = Tried::open();
    tried.company.leaves_github().expect("its settings");
    let checkout = tried.company.at(".");
    for main in ["trunk", "main"] {
        checkout.run(&["update-ref", "-d", &format!("refs/remotes/origin/{main}")]);
    }
    let ran = Process::new(tried.company.at("bin/co"))
        .args(["update", "try", "co"])
        .current_dir(tried.company.at("bin"))
        .env("HOME", tried.home.path())
        .output()
        .expect("the command");
    let said = String::from_utf8_lossy(&ran.stdout);
    let why = String::from_utf8_lossy(&ran.stderr);
    assert!(said.contains("/bin/co passed its trial"), "{said}{why}");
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
        matches!(passed, Ok(Passed::Read(records)) if records > 3),
        "{passed:?}"
    );
    assert!(!tried.folder().exists());
}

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

/// Break: copy the program over what stands there.
#[test]
fn a_claude_beside_the_program_stays_as_it_is_and_refuses_the_trial() {
    let tried = Tried::open();
    let own = tried.company.at("bin/claude");
    fs::write(&own, "somebody's own").expect("their program");

    let why = tried.run().expect_err("a name that is taken");

    assert!(why.contains("bin/claude stands there already"), "{why}");
    assert_eq!(
        fs::read_to_string(&own).expect("their program"),
        "somebody's own"
    );
}

/// Break: take no lock, or take the folder away before it.
#[test]
fn a_second_trial_leaves_the_folder_of_the_first_alone() {
    let tried = Tried::open();
    let kept = tried.folder().join("store");
    fs::create_dir_all(&kept).expect("the first one's store");
    let first =
        FileLock::try_open(&tried.folder().with_extension("lock")).expect("the lock");
    assert!(first.is_some());

    let why = tried.run().expect_err("the first is under way");

    assert!(why.starts_with("another trial is under way"), "{why}");
    assert!(kept.exists());
}

/// Fails the trial of a program that runs `instead` for each `call` at the step that `told` begins with, and keeps the
/// folder.
fn fails(call: &str, instead: &str, told: &str) {
    let tried = Tried::faulty(call, instead);

    let why = tried.run().expect_err("a wrong program");

    assert!(why.starts_with(told), "{why}");
    assert!(
        why.contains("its folder stays") && tried.folder().join("store").exists(),
        "{why}"
    );
}

/// Break: wait for the daemon's line alone, not for its end.
#[test]
fn a_daemon_that_ends_fails_its_trial_with_its_last_line() {
    fails(
        "daemon",
        "echo no socket >&2; exit 1",
        "daemon: `co daemon` ended before it said `co daemon: serving on `; its last line: no socket",
    );
}

/// Break: take an inbox's exit for the message.
#[test]
fn an_inbox_without_the_message_fails_the_trial() {
    fails("msg inbox", "exit 0", "wait: the inbox of trial-a lacks M-");
}

/// Break: ask nothing of the first take.
#[test]
fn a_take_past_an_unread_message_fails_the_trial() {
    fails("take", "exit 0", "gate: a take with M-");
}

/// Break: take the hook's exit for the hold.
#[test]
fn a_turn_that_ends_past_an_ask_fails_the_trial() {
    fails("hook stop", "exit 0", "gate: a turn ends with M-");
}

/// Break: take the verdict's exit for its line in the thread.
#[test]
fn a_verdict_that_leaves_no_line_fails_the_trial() {
    fails("verdict", "exit 0", "verdict: ");
}

/// Break: start the ringer and wait for nothing.
#[test]
fn a_ringer_that_ends_fails_the_trial() {
    fails(
        "msg ring",
        "exit 0",
        "ringer: `co msg ring` ended before it said",
    );
}

/// The program refuses a plan without a column that its own sample alone has. Break: try it with the plan of the version
/// that serves.
#[test]
fn a_program_is_tried_with_the_samples_that_it_brings() {
    let column = "sed -e '/^|/s/$/ colour |/' -e '/^|---/s/ colour |$/---|/' \"$3/plan.md\" > \"$3/new\"";
    let lays = format!("real \"$@\" && {column} && mv \"$3/new\" \"$3/plan.md\"");
    // The session is the process that the trial started, so the real program takes its place.
    let needs = "cat > \"$0.in\"; grep -q 'colour |' \"$0.in\" || { echo 'no row says its colour' >&2; exit 1; }; \
                 exec \"${0%/*}/real/${0##*/}\" \"$@\" < \"$0.in\"";

    let own = Tried::other(&[("update samples", &lays), ("plan T-0001", needs)]);
    assert_eq!(own.run(), Ok(()));
    let why = Tried::faulty("plan T-0001", needs).run();
    let why = why.expect_err("its sample has no such column");
    assert!(why.contains("no row says its colour"), "{why}");
}

/// Breaks: ask a program for its samples that does not know the call; go on where the call fails.
#[test]
fn a_program_that_brings_no_samples_is_tried_with_those_that_serve() {
    let older = Tried::other(&[
        ("commands", "real commands | grep -v '^update samples$'"),
        ("update samples", "exit 2"),
    ]);
    assert_eq!(older.run(), Ok(()));
    fails("update samples", "echo no room >&2; exit 1", "samples: ");
}

/// Break: try the program with this version's own answers whatever is named.
#[test]
fn a_question_that_another_version_has_no_answer_to_fails_the_trial_by_its_words() {
    let other = GITHUB.replace(
        "\"api repos/trial/trial/compare/\"*)",
        "\"api another/form/\"*)",
    );
    assert_ne!(other, GITHUB);

    let why = Tried::open()
        .run_with(Some(&other))
        .expect_err("no answer to the compare");

    assert!(
        why.contains("no answer to: api repos/trial/trial/compare/"),
        "{why}"
    );
}

/// Break: try the program by its own trial in place of that of the version that serves.
#[test]
fn the_version_that_serves_tries_the_program_by_its_own_trial() {
    let tried = Tried::open();
    let serving = tried.home.path().join("co-older");
    let real = env!("CARGO_BIN_EXE_co");
    serving
        .script(&format!(
            "#!/bin/sh\ncase \"$*\" in\n\"update try \"*) echo \"the older trial\" >&2; exit 1 ;;\n*) exec {real} \"$@\" ;;\nesac\n"
        ))
        .expect("the version that serves");

    let (said, passed) = tried.tried_by(&serving);

    assert!(!passed && said.contains("the older trial"), "{said}");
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

/// The version that serves reads the sample of its own version, which may lack a key that this build knows. Break: give it
/// the company's settings; or leave the sample's mark in them.
#[test]
fn the_version_that_serves_reads_the_settings_of_its_own_version() {
    let tried = Tried::open();
    let serving = tried.home.path().join("co-older");
    serving
        .script("#!/bin/sh\ncat \"${0%/*}/co-serving.toml\" >&2\nexit 1\n")
        .expect("the version that serves");
    let sample = "# its own version's\nsample = true\nowner = \"older\"\n";
    fs::write(serving.with_extension("toml"), sample).expect("its sample");

    let (said, _) = tried.tried_by(&serving);

    assert!(
        said.contains("its own version's") && !said.contains("sample = true"),
        "{said}"
    );
}
