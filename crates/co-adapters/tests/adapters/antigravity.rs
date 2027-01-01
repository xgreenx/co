//! Google's Antigravity CLI as a company member: one headless `agy` per summon. A missing sign-in and a lost
//! conversation are heard through what agy 1.5.30 printed (`tests/antigravity/RECORDING.md`); a turn's own lines are
//! built from the fields of agy's stream-json reference.

use std::{
    fs,
    path::PathBuf,
};

use co_adapters::{
    Adapter,
    AdapterError,
    Card,
    Conversation,
    Counted,
    Ended,
    Guarding,
    Install,
    Output,
    Vendor,
    Written,
};
use co_core::{
    CliTokens,
    LimitWindow,
    PlanLimit,
    company::OWNER,
};
use co_fixtures::{
    Program,
    member_name,
};
use serde::{
    Deserialize,
    Serialize,
};
use tempfile::TempDir;
use yaml_rust2::{
    Yaml,
    YamlLoader,
};

use crate::{
    heard::{
        Got,
        Recorded,
    },
    starts,
};

const MODEL: &str = "gemini-4-neon-high";
/// A stand-in for the service settings a real install reads from its table; the adapter carries them verbatim and
/// holds no value of its own.
const CLEAR: &str = "unset -m 'SAMPLE_*'";
const ASK: &str = "/probe/read";
const BODY: &str = "{}";
const PORTS: usize = 2;
const CARD: &str = "You are moss-1.\nYour loop: \"read\", then act.";
const PROMPT: &str = "Summon: M-0001\nRead it with \"co msg inbox\".";
const CONVERSATION: &str = "0b4cd6a8-1111-4000-8000-000000000000";
/// The flags of every summon, after the conversation it resumes.
const FLAGS: [&str; 11] = [
    "--agent",
    "red-team",
    "--model",
    MODEL,
    "--mode",
    "accept-edits",
    "--dangerously-skip-permissions",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
];

fn card() -> Card {
    Card {
        role: "red-team".to_owned(),
        name: member_name("moss-1"),
        text: CARD.to_owned(),
    }
}

/// The stdin line of a summon.
#[derive(Debug, Deserialize, PartialEq)]
struct Prompt {
    message: Content,
    event: String,
}

#[derive(Debug, Deserialize, PartialEq)]
struct Content {
    content: String,
}

/// A line of a turn agy prints, by the fields of its stream-json reference.
#[derive(Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Line<'a> {
    Init { conversation_id: &'a str },
    StepUpdate { step_update: Step<'a> },
    Result { result: Outcome<'a> },
}

#[derive(Serialize)]
struct Step<'a> {
    step_type: &'a str,
    text_delta: &'a str,
    state: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    usage: Option<Usage>,
}

/// The tokens of a step, or of the whole conversation in a result.
#[derive(Clone, Copy, Serialize)]
struct Usage {
    input_tokens: u64,
    output_tokens: u64,
    thinking_tokens: u64,
    cache_read_tokens: u64,
    total_tokens: u64,
}

#[derive(Serialize)]
struct Outcome<'a> {
    conversation_id: &'a str,
    status: &'a str,
    error: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    usage: Option<Usage>,
}

impl Line<'_> {
    fn text(&self) -> String {
        serde_json::to_string(self).expect("a line")
    }
}

/// An agy install and the CLI's home, in one test's own folder.
struct Installed {
    root: TempDir,
}

impl Installed {
    fn new() -> Installed {
        let root = TempDir::new().expect("a folder");
        let installed = Installed { root };
        fs::write(installed.executable(), "").expect("the executable");
        installed
    }

    fn executable(&self) -> PathBuf {
        self.root.path().join("antigravity")
    }

    fn install(&self) -> Install {
        Install {
            program: starts::free(self.executable(), self.root.path()),
            model: MODEL.to_owned(),
            folder: self.root.path().to_owned(),
            guard: Some(guarding()),
        }
    }

    fn adapter(&self) -> Box<dyn Adapter> {
        Vendor::Antigravity
            .adapter(self.install())
            .expect("an adapter")
    }
}

fn guarding() -> Guarding {
    Guarding {
        clear: CLEAR.to_owned(),
        ports: PORTS,
        ask: ASK.to_owned(),
        body: BODY.to_owned(),
        headers: vec![("X-Sample".to_owned(), "1".to_owned())],
    }
}

/// Break: write the front matter with `format!`, and the name is a boolean.
#[test]
fn a_role_that_yaml_reads_as_a_boolean_stays_a_name() {
    let installed = Installed::new();
    let mut adapter = installed.adapter();
    let card = Card {
        role: "true".to_owned(),
        ..card()
    };

    let written = adapter
        .setup(&card, &installed.root.path().join("state"))
        .expect("the setup");

    let front = written[0]
        .text
        .split("\n---\n")
        .next()
        .expect("the front matter");
    let docs = YamlLoader::load_from_str(front).expect("the front matter is YAML");
    let fields = &docs[0];
    assert_eq!(fields["mainAgent"], Yaml::Boolean(true));
    assert_eq!(fields["name"].as_str(), Some("true"));
    assert_eq!(
        fields["description"].as_str(),
        Some("moss-1, the company's true")
    );
}

/// Break: take the role as the file name unchecked.
#[test]
fn a_role_that_is_no_plain_name_is_refused() {
    let installed = Installed::new();
    let mut adapter = installed.adapter();
    let card = Card {
        role: "../red-team".to_owned(),
        ..card()
    };

    let refused = adapter
        .setup(&card, &installed.root.path().join("state"))
        .expect_err("a role with a slash names no file");
    assert!(
        matches!(refused, AdapterError::AgentFile { ref role, .. } if role == "../red-team"),
        "{refused:?}"
    );
}

#[test]
fn the_setup_writes_the_main_agent_and_settings_with_no_credits() {
    let installed = Installed::new();
    let mut adapter = installed.adapter();

    let written = adapter
        .setup(&card(), &installed.root.path().join("state"))
        .expect("the setup");

    assert_eq!(
        written,
        [
            Written {
                path: PathBuf::from(".gemini/config/agents/red-team.md"),
                text: format!(
                    "---\nname: red-team\ndescription: \"moss-1, the company's red-team\"\nmainAgent: true\ntools:\n  - \
                     run_command\n---\n{CARD}"
                ),
            },
            Written {
                path: PathBuf::from(".gemini/antigravity-cli/settings.json"),
                text: "{\n  \"enableTerminalSandbox\": false,\n  \"useG1Credits\": false\n}\n".to_owned(),
            },
            Written {
                path: PathBuf::from(".zshenv"),
                text: format!("{CLEAR}\n"),
            },
        ]
    );
    assert_eq!(adapter.skills(), PathBuf::from(".gemini/config/skills"));
    assert_eq!(
        adapter.env(),
        [
            ("AGY_CLI_DISABLE_AUTO_UPDATE", "true".to_owned()),
            ("SSH_TTY", "file".to_owned()),
        ]
    );
}

/// The clearing line written before each start comes verbatim from the settings.
#[test]
fn before_start_writes_the_clearing_line_from_the_settings() {
    let installed = Installed::new();
    let adapter = installed.adapter();

    assert_eq!(
        adapter.before_start(),
        [Written {
            path: PathBuf::from(".zshenv"),
            text: format!("{CLEAR}\n"),
        }]
    );
}

/// The start-time check takes the port count, the path, and the body from the settings, unchanged.
#[test]
fn the_guard_carries_the_settings_values() {
    let installed = Installed::new();
    let adapter = installed.adapter();

    assert_eq!(adapter.guard(), Some(guarding()));
}

/// agy serves on this machine, so an install whose settings name no service does not start.
#[test]
fn an_install_without_service_settings_is_refused() {
    let installed = Installed::new();
    let install = Install {
        guard: None,
        ..installed.install()
    };

    let refused = Vendor::Antigravity
        .adapter(install)
        .err()
        .expect("agy needs its service settings");
    assert!(
        matches!(refused, AdapterError::Service { vendor } if vendor == Vendor::Antigravity),
        "{refused:?}"
    );
}

/// An empty value in the service settings is as good as missing: agy does not start.
#[test]
fn an_install_with_an_empty_service_value_is_refused() {
    let installed = Installed::new();
    let install = Install {
        guard: Some(Guarding {
            ask: String::new(),
            ..guarding()
        }),
        ..installed.install()
    };

    let refused = Vendor::Antigravity
        .adapter(install)
        .err()
        .expect("an empty value is as good as missing");
    assert!(
        matches!(refused, AdapterError::Service { vendor } if vendor == Vendor::Antigravity),
        "{refused:?}"
    );
}

#[test]
fn a_new_conversation_reads_the_prompt_as_one_stream_json_line() {
    let installed = Installed::new();
    let mut adapter = installed.adapter();

    let turn = adapter.turn(&card(), None, PROMPT).expect("the turn");

    assert_eq!(turn.args, FLAGS);
    let text = String::from_utf8(turn.stdin).expect("UTF-8");
    let (line, rest) = text.split_once('\n').expect("one line");
    assert_eq!(rest, "");
    assert_eq!(
        serde_json::from_str::<Prompt>(line).expect("a prompt line"),
        Prompt {
            message: Content {
                content: PROMPT.to_owned(),
            },
            event: "user".to_owned(),
        }
    );
}

#[test]
fn a_summon_resumes_the_conversation_it_names() {
    let installed = Installed::new();
    let mut adapter = installed.adapter();

    let turn = adapter
        .turn(
            &card(),
            Some(&Conversation(CONVERSATION.to_owned())),
            PROMPT,
        )
        .expect("the turn");

    let mut expected = vec!["--conversation", CONVERSATION];
    expected.extend(FLAGS);
    assert_eq!(turn.args, expected);
}

/// The numbers are a real conversation's: its third turn, read partly from the cache.
#[test]
fn a_finished_step_counts_its_call_and_a_result_counts_nothing_again() {
    let adapter = Installed::new().adapter();
    let step = |state, usage| Line::StepUpdate {
        step_update: Step {
            step_type: "agent_response",
            text_delta: "ok",
            state,
            usage,
        },
    };
    let call = Usage {
        input_tokens: 2268,
        output_tokens: 25,
        thinking_tokens: 9,
        cache_read_tokens: 7701,
        total_tokens: 2293,
    };
    let result = Line::Result {
        result: Outcome {
            conversation_id: CONVERSATION,
            status: "SUCCESS",
            error: "",
            usage: Some(Usage {
                input_tokens: 21543,
                output_tokens: 67,
                thinking_tokens: 41,
                cache_read_tokens: 7701,
                total_tokens: 21610,
            }),
        },
    };
    let lines = [
        step("ACTIVE", Some(call)),
        step("DONE", None),
        step("DONE", Some(call)),
        result,
    ];

    let counted: Vec<Counted> = lines
        .iter()
        .filter_map(|line| adapter.counted(&line.text()))
        .collect();

    assert_eq!(
        counted,
        [Counted::Call(CliTokens {
            input: 2268,
            cache_read: 7701,
            output: 25,
        })]
    );
}

#[test]
fn a_turn_names_its_conversation_first_and_ends_as_its_result_says() {
    let installed = Installed::new();
    let mut adapter = installed.adapter();
    let lines = [
        Line::Init {
            conversation_id: CONVERSATION,
        },
        Line::StepUpdate {
            step_update: Step {
                step_type: "agent_response",
                text_delta: "done",
                state: "DONE",
                usage: None,
            },
        },
        Line::Result {
            result: Outcome {
                conversation_id: CONVERSATION,
                status: "SUCCESS",
                error: "",
                usage: None,
            },
        },
    ];

    let got: Vec<Got> = lines
        .iter()
        .filter_map(|line| adapter.heard(Output::Stdout, &line.text()))
        .map(Got::of)
        .collect();

    assert_eq!(
        got,
        [
            Got::Started(CONVERSATION.to_owned()),
            Got::Ended(Ended::Done)
        ]
    );
}

/// An `init` naming no conversation, on a resumed turn, would make the next summon start anew.
#[test]
fn an_init_that_names_no_conversation_is_ignored() {
    let installed = Installed::new();
    let mut adapter = installed.adapter();

    let heard = adapter.heard(
        Output::Stdout,
        &Line::Init {
            conversation_id: "",
        }
        .text(),
    );

    assert!(heard.is_none(), "{heard:?}");
}

#[test]
fn a_turn_the_usage_limit_refused_ends_limited_and_another_error_fails() {
    let installed = Installed::new();
    let mut adapter = installed.adapter();
    let ended = |error: &'static str| Line::Result {
        result: Outcome {
            conversation_id: CONVERSATION,
            status: "ERROR",
            error,
            usage: None,
        },
    };

    let got: Vec<Got> = [
        ended("RESOURCE_EXHAUSTED: Quota exceeded for Gemini 4 Neon"),
        ended("model unavailable"),
        ended(""),
    ]
    .iter()
    .filter_map(|line| adapter.heard(Output::Stdout, &line.text()))
    .map(Got::of)
    .collect();

    assert_eq!(
        got,
        [
            Got::Ended(Ended::Limited {
                error: "RESOURCE_EXHAUSTED: Quota exceeded for Gemini 4 Neon".to_owned(),
                refresh: None,
            }),
            Got::Ended(Ended::Failed("model unavailable".to_owned())),
            Got::Ended(Ended::Failed("the turn ended ERROR".to_owned())),
        ]
    );
}

#[test]
fn a_conversation_agy_no_longer_has_is_heard_lost() {
    let installed = Installed::new();
    let mut adapter = installed.adapter();

    let got = adapter.hear(&[
        (Output::Stdout, "lost.stdout"),
        (Output::Stderr, "lost.stderr"),
    ]);

    assert_eq!(got, [Got::Lost]);
}

#[test]
fn an_agy_that_asks_for_a_sign_in_is_heard_signed_out() {
    let installed = Installed::new();
    let mut adapter = installed.adapter();

    let got = adapter.hear(&[
        (Output::Stdout, "signed-out.stdout"),
        (Output::Stderr, "signed-out.stderr"),
    ]);

    assert_eq!(
        got,
        [
            Got::Ended(Ended::Failed(
                "authentication failed or timed out".to_owned()
            )),
            Got::SignedOut,
        ]
    );
}

/// Break: take each exit 1 for a missing sign-in.
#[test]
fn only_a_status_that_finds_no_sign_in_names_the_owners_step() {
    let installed = Installed::new();
    let home = installed.root.path().join("state");
    let asks = |script: &str| {
        installed
            .executable()
            .script(&format!("#!/bin/sh\n{script}\n"))
            .expect("the executable");
        installed.adapter().signed_in(&card(), &home)
    };
    let recorded = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/antigravity/status.stderr"
    );

    asks(r#"[ "$*" = "login --status" ]"#).expect("a sign-in");
    let missing = asks(&format!("cat '{recorded}' >&2; exit 1")).expect_err("no sign-in");
    let broke =
        asks("echo 'Error: deadline exceeded' >&2; exit 1").expect_err("no answer");

    assert_eq!(
        missing.to_string(),
        format!(
            "antigravity's sign-in is missing: the member needs `co harness cli moss-1 -- login`, which {OWNER} runs in a \
             terminal"
        )
    );
    assert!(matches!(broke, AdapterError::Run { .. }), "{broke:?}");
}

#[test]
fn a_line_that_is_no_json_is_unread_and_a_blank_one_ignored() {
    let installed = Installed::new();
    let mut adapter = installed.adapter();

    let got: Vec<Got> = ["agy: loading", ""]
        .into_iter()
        .filter_map(|line| adapter.heard(Output::Stdout, line))
        .map(Got::of)
        .collect();

    assert_eq!(got, [Got::Unread("agy: loading".to_owned())]);
}

#[test]
fn an_agy_that_is_not_installed_is_refused() {
    let installed = Installed::new();
    fs::remove_file(installed.executable()).expect("the executable goes");

    let error = Vendor::Antigravity
        .adapter(installed.install())
        .err()
        .expect("refused");

    assert!(
        matches!(&error, AdapterError::Missing { vendor: Vendor::Antigravity, path } if *path == installed.executable()),
        "{error:?}"
    );
}

/// agy's answer to `usage --json`, kept from the launcher's read on 2026-12-14 (`tests/antigravity/RECORDING.md`).
const USAGE: &str = include_str!("../antigravity/usage.json");

/// An agy that answers `usage --json` with `$HOME/usage.json`, when its updates are off.
const USAGE_CLI: &str = "#!/bin/sh\n[ \"$*\" = \"usage --json\" ] || exit 9\n[ \"$AGY_CLI_DISABLE_AUTO_UPDATE\" = true ] || exit 8\ncat \"$HOME/usage.json\"\n";

#[test]
fn a_usage_read_asks_agy_under_the_members_home_for_each_groups_limits_on() {
    let installed = Installed::new();
    installed.executable().script(USAGE_CLI).expect("the CLI");
    let home = installed.root.path().join("state");
    fs::create_dir(&home).expect("the CLI's home");
    fs::write(home.join("usage.json"), USAGE).expect("the answer");
    let adapter = installed.adapter();

    let read = adapter
        .usage()
        .read(&home, &adapter.env())
        .expect("the usage");

    let limit = |group: &str, window, used, reset: Option<&str>| PlanLimit {
        group: group.to_owned(),
        window,
        used,
        reset: reset.map(|reset| reset.parse().expect("a time")),
    };
    assert_eq!(
        read.limits,
        [
            limit(
                "Gemini Models",
                LimitWindow::Week,
                1.0,
                Some("2026-04-19T08:00:00Z")
            ),
            limit("Claude and GPT models", LimitWindow::Week, 0.0, None),
            limit("Claude and GPT models", LimitWindow::FiveHours, 0.0, None),
        ]
    );
    assert_eq!(read.answer, USAGE.trim());
}
