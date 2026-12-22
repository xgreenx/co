//! The Kimi Code CLI as a company member: one `kimi -p` per summon, heard through what Kimi 2.10.0 printed
//! (`tests/kimi/RECORDING.md`).

use std::fs;
use std::path::{Path, PathBuf};

use co_adapters::{Adapter, AdapterError, Card, Conversation, Ended, Heard, Install, Output, Turn, Vendor, Written};
use co_core::company::OWNER;
use co_core::{LimitWindow, MemberName, PlanLimit};
use co_fixtures::Program;
use tempfile::TempDir;

const MODEL: &str = "kimi-code/k3.1-pro";
const CARD: &str = "You are ruby-1.\nYour loop: \"read\", then act.";
const PROMPT: &str = "Summon: M-0001";
/// The session `new.stdout` started.
const STARTED: &str = "session_23105433-d2f5-4156-8308-feec48682278";
/// The session `resume.stdout` resumed.
const RESUMED: &str = "session_b165d03d-97e3-4f67-a106-26e2d72379e9";
/// The models `kimi login` lists in Kimi's settings, each a table named `kimi-code/<id>`.
const SIGNED_IN: &str = r#"[models."kimi-code/k3.1-pro"]
provider = "managed:kimi-code"
model = "k3.1-pro"
max_context_size = 262144

[models."kimi-code/k3-turbo"]
provider = "managed:kimi-code"
model = "k3-turbo"
max_context_size = 262144
"#;

fn card() -> Card {
    Card {
        role: "red-team".to_owned(),
        name: MemberName("ruby-1".to_owned()),
        text: CARD.to_owned(),
    }
}

/// What the launcher heard, as tests compare it.
#[derive(Debug, PartialEq)]
enum Got {
    Started(String),
    Ended(Ended),
    Finished(String),
    Halt(String),
    Unread(String),
    Lost,
}

impl Got {
    fn of(heard: Heard) -> Got {
        match heard {
            Heard::Started(conversation) => Got::Started(conversation.0),
            Heard::Ended(ended) => Got::Ended(ended),
            Heard::Finished(conversation) => Got::Finished(conversation.0),
            Heard::Halt(error) => Got::Halt(error.to_string()),
            Heard::Unread(line) => Got::Unread(line),
            Heard::Lost => Got::Lost,
        }
    }
}

/// A Kimi install and the CLI's home, in one test's own folder.
struct Installed {
    root: TempDir,
}

impl Installed {
    fn new() -> Installed {
        let root = TempDir::new().expect("a folder");
        let installed = Installed { root };
        fs::create_dir_all(installed.home().join(".kimi-code")).expect("Kimi's folder");
        fs::write(installed.executable(), "").expect("the executable");
        installed
    }

    fn executable(&self) -> PathBuf {
        self.root.path().join("kimi")
    }

    /// The CLI's `HOME`, as the launcher sets it.
    fn home(&self) -> PathBuf {
        self.root.path().join("state")
    }

    fn install(&self) -> Install {
        Install {
            executable: self.executable(),
            model: MODEL.to_owned(),
            folder: self.root.path().to_owned(),
        }
    }

    fn adapter(&self) -> Box<dyn Adapter> {
        Vendor::Kimi.adapter(self.install()).expect("an adapter")
    }

    /// The owner's `kimi login`, leaving `settings` as Kimi's settings.
    fn sign_in(&self, settings: &str) {
        fs::write(self.home().join(".kimi-code/config.toml"), settings).expect("the settings");
    }
}

/// Every line of each recorded file, in turn, as the launcher hears it.
fn hear(adapter: &mut dyn Adapter, files: &[(Output, &str)]) -> Vec<Got> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/kimi");
    let mut got = Vec::new();
    for (from, file) in files {
        let text = fs::read_to_string(folder.join(file)).expect("a recording");
        got.extend(text.lines().filter_map(|line| adapter.heard(*from, line)).map(Got::of));
    }
    got
}

fn argv(turn: &Turn) -> Vec<String> {
    turn.argv
        .iter()
        .map(|arg| arg.to_str().expect("UTF-8").to_owned())
        .collect()
}

#[test]
fn a_new_session_runs_on_the_card_and_is_kept_at_the_turns_end() {
    let installed = Installed::new();
    installed.sign_in(SIGNED_IN);
    let mut adapter = installed.adapter();

    let written = adapter.setup(&card(), &installed.home()).expect("the setup");
    let turn = adapter.turn(&card(), None, PROMPT).expect("the turn");

    assert_eq!(
        written,
        [Written {
            path: PathBuf::from(".kimi-code/SYSTEM.md"),
            text: CARD.to_owned(),
        }]
    );
    assert_eq!(adapter.skills(), PathBuf::from(".kimi-code/skills"));
    assert_eq!(
        adapter.env(),
        [
            ("KIMI_DISABLE_TELEMETRY", "1".to_owned()),
            ("KIMI_CODE_NO_AUTO_UPDATE", "1".to_owned()),
        ]
    );
    let exe = installed.executable().display().to_string();
    assert_eq!(
        argv(&turn),
        [
            exe.as_str(),
            "--output-format",
            "stream-json",
            "-m",
            MODEL,
            "-p",
            PROMPT
        ]
    );
    assert!(turn.stdin.is_empty());
    assert_eq!(
        hear(adapter.as_mut(), &[(Output::Stdout, "new.stdout")]),
        [Got::Finished(STARTED.to_owned())]
    );
}

#[test]
fn a_summon_resumes_the_session_it_names() {
    let installed = Installed::new();
    let mut adapter = installed.adapter();

    let turn = adapter
        .turn(&card(), Some(&Conversation(RESUMED.to_owned())), PROMPT)
        .expect("the turn");

    let exe = installed.executable().display().to_string();
    assert_eq!(
        argv(&turn),
        [
            exe.as_str(),
            "--output-format",
            "stream-json",
            "-m",
            MODEL,
            "-S",
            RESUMED,
            "-p",
            PROMPT
        ]
    );
    assert_eq!(
        hear(adapter.as_mut(), &[(Output::Stdout, "resume.stdout")]),
        [Got::Finished(RESUMED.to_owned())]
    );
}

#[test]
fn a_session_kimi_no_longer_has_is_heard_lost() {
    let installed = Installed::new();
    let mut adapter = installed.adapter();

    assert_eq!(hear(adapter.as_mut(), &[(Output::Stderr, "lost.stderr")]), [Got::Lost]);
}

#[test]
fn a_turn_the_usage_limit_refused_after_kimis_retries_ends_limited() {
    let installed = Installed::new();
    let mut adapter = installed.adapter();

    let got = hear(
        adapter.as_mut(),
        &[(Output::Stdout, "limit.stdout"), (Output::Stderr, "limit.stderr")],
    );

    assert_eq!(
        got,
        [Got::Ended(Ended::Limited {
            error: "mock 429".to_owned(),
            refresh: None,
        })]
    );
}

#[test]
fn a_turn_failed_by_another_cause_fails() {
    let installed = Installed::new();
    let mut adapter = installed.adapter();

    let got = hear(
        adapter.as_mut(),
        &[(Output::Stdout, "failed.stdout"), (Output::Stderr, "failed.stderr")],
    );

    assert_eq!(
        got,
        [Got::Ended(Ended::Failed(
            "Prompt turn ended with reason: failed".to_owned()
        ))]
    );
}

/// A limit one summon's retries met is no cause of the next summon's failure.
#[test]
fn a_limit_an_earlier_summon_met_leaves_the_next_failure_a_failure() {
    let installed = Installed::new();
    let mut adapter = installed.adapter();
    hear(adapter.as_mut(), &[(Output::Stdout, "limit.stdout")]);

    adapter.turn(&card(), None, PROMPT).expect("the turn");
    let got = hear(adapter.as_mut(), &[(Output::Stderr, "failed.stderr")]);

    assert_eq!(
        got,
        [Got::Ended(Ended::Failed(
            "Prompt turn ended with reason: failed".to_owned()
        ))]
    );
}

#[test]
fn a_line_that_is_no_json_is_unread_and_a_blank_one_ignored() {
    let installed = Installed::new();
    let mut adapter = installed.adapter();

    let got: Vec<Got> = ["Warning: config reloaded", "", "  "]
        .into_iter()
        .filter_map(|line| adapter.heard(Output::Stdout, line))
        .map(Got::of)
        .collect();

    assert_eq!(got, [Got::Unread("Warning: config reloaded".to_owned())]);
}

#[test]
fn a_member_kimi_has_not_signed_in_halts_on_the_owners_step() {
    let installed = Installed::new();
    let mut adapter = installed.adapter();

    let error = adapter.setup(&card(), &installed.home()).expect_err("no sign-in");

    let home = installed.home().display().to_string();
    assert!(
        matches!(
            error,
            AdapterError::SignIn {
                vendor: Vendor::Kimi,
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        format!("kimi's sign-in is missing: ruby-1 needs `kimi login` with HOME={home}, {OWNER}'s step in SETUP.md 5j")
    );
}

#[test]
fn a_sign_in_that_lists_no_such_model_halts_naming_those_it_lists() {
    let installed = Installed::new();
    installed.sign_in(&SIGNED_IN.replace("kimi-code/k3.1-pro", "kimi-code/k3"));
    let mut adapter = installed.adapter();

    let error = adapter.setup(&card(), &installed.home()).expect_err("no such model");

    let text = error.to_string();
    assert!(
        matches!(
            error,
            AdapterError::SignIn {
                vendor: Vendor::Kimi,
                ..
            }
        ),
        "{error:?}"
    );
    assert!(
        text.starts_with(
            "kimi's sign-in lists no model kimi-code/k3.1-pro (it lists kimi-code/k3, kimi-code/k3-turbo)"
        ),
        "{text}"
    );
}

/// Kimi's settings also hold a provider's key: a line that does not parse is named by its number, never quoted.
#[test]
fn settings_that_do_not_parse_halt_without_quoting_them() {
    let installed = Installed::new();
    let key = "sk-planted-0b4cd6a8";
    installed.sign_in(&format!(
        "[providers.mock]\napi_key = \"{key}\ntype = \"openai\"\n{SIGNED_IN}"
    ));
    let mut adapter = installed.adapter();

    let error = adapter
        .setup(&card(), &installed.home())
        .expect_err("settings that do not parse");

    let path = installed.home().join(".kimi-code/config.toml");
    let text = error.to_string();
    assert!(
        matches!(&error, AdapterError::Io { path: at, .. } if *at == path),
        "{error:?}"
    );
    assert!(!text.contains(key), "{text}");
    assert_eq!(text, format!("{}: does not parse as TOML at line 2", path.display()));
}

#[test]
fn a_kimi_that_is_not_installed_is_refused() {
    let installed = Installed::new();
    fs::remove_file(installed.executable()).expect("the executable goes");

    let error = Vendor::Kimi.adapter(installed.install()).err().expect("refused");

    assert!(
        matches!(&error, AdapterError::Missing { vendor: Vendor::Kimi, path } if *path == installed.executable()),
        "{error:?}"
    );
}

/// The fake `kimi web`, which answers the usage route with `$HOME/usage.json` (`tests/kimi/fake_web.rs`).
const FAKE_WEB: &str = env!("CARGO_BIN_EXE_fake-kimi-web");

impl Installed {
    /// A Kimi whose `kimi web` answers the usage route with `answer`.
    fn serving(answer: &str) -> Installed {
        let installed = Installed::new();
        installed
            .executable()
            .copy_of(Path::new(FAKE_WEB))
            .expect("the fake kimi web");
        fs::write(installed.home().join("usage.json"), answer).expect("the answer");
        installed
    }
}

#[test]
fn a_usage_read_asks_kimi_web_with_its_runs_token_for_the_plans_limits() {
    let installed = Installed::serving(include_str!("../kimi/usage.json"));
    let adapter = installed.adapter();

    let read = adapter
        .usage()
        .read(&installed.home(), &adapter.env())
        .expect("the usage");

    let limit = |group: &str, window, used, reset: &str| PlanLimit {
        group: group.to_owned(),
        window,
        used,
        reset: Some(reset.parse().expect("a time")),
    };
    assert_eq!(
        read.limits,
        [
            limit("", LimitWindow::FiveHours, 0.25, "2026-12-12T14:00:00Z"),
            limit("", LimitWindow::Week, 0.5, "2026-12-18T09:00:00Z"),
            limit("", LimitWindow::Month, 0.125, "2027-01-01T00:00:00Z"),
            limit("code", LimitWindow::Month, 0.0625, "2027-01-01T00:00:00Z"),
        ]
    );
}

#[test]
fn a_usage_read_of_a_kimi_with_no_sign_in_fails_with_kimis_words() {
    let installed = Installed::serving(include_str!("../kimi/usage-signed-out.json"));
    let adapter = installed.adapter();

    let read = adapter.usage().read(&installed.home(), &adapter.env());

    let Err(AdapterError::Usage { vendor, why }) = read else {
        panic!("a failed usage read, not {read:?}");
    };
    assert_eq!(vendor, Vendor::Kimi);
    assert_eq!(
        why,
        "kimi answered no usage: No token for \"kimi-code\". Run /login to authenticate."
    );
}

/// Break: read an ended output as the deadline's, and the error names 30 seconds nobody waited.
#[test]
fn a_usage_read_of_a_kimi_that_ends_at_once_says_its_output_ended() {
    let installed = Installed::new();
    installed.executable().script("#!/bin/sh\nexit 1\n").expect("the CLI");
    let adapter = installed.adapter();

    let read = adapter.usage().read(&installed.home(), &adapter.env());

    let Err(AdapterError::Usage { why, .. }) = read else {
        panic!("a failed usage read, not {read:?}");
    };
    assert_eq!(why, "the CLI's output ended before its answer");
}

#[test]
fn a_usage_read_follows_kimi_web_to_the_next_port_when_its_own_was_taken() {
    let installed = Installed::serving(include_str!("../kimi/usage.json"));
    fs::write(installed.home().join("origin"), "next").expect("the move");
    let adapter = installed.adapter();

    let read = adapter
        .usage()
        .read(&installed.home(), &adapter.env())
        .expect("the usage");

    assert_eq!(read.limits.len(), 4, "{read:?}");
}

#[test]
fn a_usage_read_sends_no_token_to_a_kimi_web_serving_beyond_loopback() {
    let installed = Installed::serving(include_str!("../kimi/usage.json"));
    fs::write(installed.home().join("origin"), "all").expect("the move");
    let adapter = installed.adapter();

    let read = adapter.usage().read(&installed.home(), &adapter.env());

    let Err(AdapterError::Usage { vendor, why }) = read else {
        panic!("a refused usage read, not {read:?}");
    };
    assert_eq!(vendor, Vendor::Kimi);
    assert!(why.contains("not this machine's loopback"), "{why}");
}
