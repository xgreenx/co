//! The Codex CLI as a company member: one `codex exec --json` per summon, with Codex's home in the launcher's folder.
//! Each summon runs `fake-codex`, which answers with what Codex 0.177.4 printed (`tests/codex/RECORDING.md`).

use std::{
    borrow::Cow,
    collections::BTreeMap,
    fs::{
        self,
        DirBuilder,
        Permissions,
    },
    io::Write,
    os::unix::fs::{
        DirBuilderExt,
        PermissionsExt,
        symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    process::Stdio,
};

use co_adapters::{
    Adapter,
    AdapterError,
    Card,
    Conversation,
    Counted,
    Ended,
    Install,
    Output,
    Turn,
    Vendor,
    codex::{
        HOME,
        HOST,
    },
};
use co_core::{
    CliTokens,
    LimitWindow,
    PlanLimit,
};
use co_fixtures::{
    Program,
    member_name,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use tempfile::TempDir;

use crate::{
    heard::{
        Got,
        Recorded,
    },
    starts,
};

/// The fake Codex CLI.
const FAKE: &str = env!("CARGO_BIN_EXE_fake-codex");
const MODEL: &str = "gpt-6.3-astra";
/// The thread the recorded lines name.
const THREAD: &str = "01a28956-2f83-7b53-a6d8-ef397b2d5045";
/// A thread Codex never had.
const LOST: &str = "0199bbbb-0000-7000-8000-000000000000";
const CARD: &str = "You are amber-1.\nYour loop: \"read\", then act.";

fn card() -> Card {
    Card {
        role: "developer".to_owned(),
        name: member_name("amber-1"),
        text: CARD.to_owned(),
    }
}

/// What sits beside the CLI where its code-mode host belongs.
#[derive(Clone, Copy, Debug)]
enum Host {
    Executable,
    Missing,
    Unexecutable,
    Folder,
}

/// A Codex install, the launcher's folder, the CLI's home and the member's work folder, in one test's own folder.
struct Installed {
    root: TempDir,
}

impl Installed {
    fn with(host: Host) -> Installed {
        let root = TempDir::new().expect("a folder");
        let installed = Installed { root };
        for folder in [
            installed.opt(),
            installed.launcher(),
            installed.user(),
            installed.work(),
        ] {
            fs::create_dir(folder).expect("a folder");
        }
        installed
            .opt()
            .join("codex")
            .copy_of(Path::new(FAKE))
            .expect("the fake codex");
        let host_path = installed.opt().join(HOST);
        match host {
            Host::Executable | Host::Unexecutable => {
                fs::write(&host_path, "").expect("the host");
                let mode = if matches!(host, Host::Executable) {
                    0o755
                } else {
                    0o644
                };
                fs::set_permissions(&host_path, Permissions::from_mode(mode))
                    .expect("the host's mode");
            }
            Host::Folder => fs::create_dir(&host_path).expect("a folder"),
            Host::Missing => {}
        }
        installed
    }

    fn opt(&self) -> PathBuf {
        self.root.path().join("opt")
    }

    fn launcher(&self) -> PathBuf {
        self.root.path().join("launcher")
    }

    /// The CLI's `HOME`, as the launcher sets it.
    fn user(&self) -> PathBuf {
        self.root.path().join("user")
    }

    fn work(&self) -> PathBuf {
        self.root.path().join("work")
    }

    /// Codex's home, `CODEX_HOME`.
    fn home(&self) -> PathBuf {
        self.launcher().join(HOME)
    }

    fn install(&self) -> Install {
        Install {
            program: starts::free(self.opt().join("codex"), &self.launcher()),
            model: MODEL.to_owned(),
            folder: self.launcher(),
            guard: None,
        }
    }

    fn adapter(&self) -> Box<dyn Adapter> {
        Vendor::Codex.adapter(self.install()).expect("an adapter")
    }

    /// The owner's `codex login` under Codex's home: a sign-in file in a folder it makes with the umask's mode.
    fn sign_in(&self) {
        DirBuilder::new()
            .mode(0o755)
            .create(self.home())
            .expect("Codex's home");
        fs::write(self.home().join("auth.json"), "{\"kept\": true}").expect("a sign-in");
    }

    /// The launcher's summon: setup, then the turn's argv and stdin.
    fn turn(
        &self,
        adapter: &mut dyn Adapter,
        conversation: Option<&str>,
        prompt: &str,
    ) -> Result<Planned, AdapterError> {
        adapter.setup(&card(), &self.user())?;
        let conversation = conversation.map(|id| Conversation(id.to_owned()));
        let turn = adapter.turn(&card(), conversation.as_ref(), prompt)?;
        let program = adapter.program();
        let start =
            program.start(adapter.vendor(), &turn.args, &self.user(), &adapter.env())?;
        let command = start.command().expect("a command");
        let args = command.get_args().map(|arg| arg.to_string_lossy());
        let args = args.map(Cow::into_owned).collect();
        Ok(Planned { turn, args })
    }

    /// Runs `planned` to its exit in the work folder, as the launcher does, and hears each line it printed.
    fn run(&self, adapter: &mut dyn Adapter, planned: &Planned) -> Vec<Got> {
        let turn = &planned.turn;
        let start = adapter.program().start(
            adapter.vendor(),
            &turn.args,
            &self.user(),
            &adapter.env(),
        );
        let mut child = start
            .map(|start| start.command().expect("a command"))
            .expect("a start")
            .current_dir(self.work())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("codex starts");
        let mut stdin = child.stdin.take().expect("its stdin");
        stdin.write_all(&turn.stdin).expect("the prompt");
        drop(stdin);
        let output = child.wait_with_output().expect("codex ends");
        let mut got = Vec::new();
        for (from, bytes) in [
            (Output::Stdout, &output.stdout),
            (Output::Stderr, &output.stderr),
        ] {
            for line in String::from_utf8_lossy(bytes).lines() {
                got.extend(adapter.heard(from, line).map(Got::of));
            }
        }
        got
    }

    fn summon(
        &self,
        adapter: &mut dyn Adapter,
        conversation: Option<&str>,
        prompt: &str,
    ) -> Vec<Got> {
        let turn = self.turn(adapter, conversation, prompt).expect("a turn");
        self.run(adapter, &turn)
    }
}

/// The settings a summon's `-c` switches give Codex. A switch this does not name fails the read.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Switches {
    sandbox_mode: String,
    approval_policy: String,
    cli_auth_credentials_store: String,
    project_doc_max_bytes: i64,
    project_root_markers: Vec<String>,
    check_for_update_on_startup: bool,
    analytics: Enabled,
    feedback: Enabled,
    otel: Otel,
    features: Features,
    web_search: String,
    agents: Enabled,
    hooks: Hooks,
    shell_environment_policy: Policy,
    developer_instructions: Option<String>,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Enabled {
    enabled: bool,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Otel {
    exporter: String,
    metrics_exporter: String,
    trace_exporter: String,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Features {
    apps: bool,
    plugins: bool,
    memories: bool,
    view_image: bool,
    image_generation: bool,
    goals: bool,
    hooks: bool,
}

/// The hooks of a start, and what Codex holds of each by its key.
#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Hooks {
    #[serde(rename = "PreToolUse")]
    pre_tool_use: Vec<Matched>,
    state: BTreeMap<String, Known>,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Matched {
    matcher: String,
    hooks: Vec<Hook>,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Hook {
    r#type: String,
    command: String,
    #[serde(rename = "onFailure")]
    on_failure: String,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Known {
    enabled: bool,
    trusted_hash: String,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Policy {
    inherit: String,
    exclude: Vec<String>,
}

/// A summon's turn, with the words that its program starts with.
#[derive(Debug)]
struct Planned {
    turn: Turn,
    args: Vec<String>,
}

impl Planned {
    /// The turn's switches, each `-c key=value`, read as the TOML Codex reads them.
    fn switches(&self) -> Switches {
        let values: Vec<&str> = self
            .args
            .windows(2)
            .filter(|pair| pair[0] == "-c")
            .map(|pair| pair[1].as_str())
            .collect();
        toml::from_str(&values.join("\n")).expect("switches Codex reads")
    }
}

/// A line `codex exec --json` prints, by its `type`.
#[derive(Serialize)]
#[serde(tag = "type")]
enum Printed {
    #[serde(rename = "turn.started")]
    TurnStarted,
    #[serde(rename = "item.completed")]
    ItemCompleted,
    #[serde(rename = "turn.failed")]
    TurnFailed { error: Failure },
}

/// A failed turn's error.
#[derive(Serialize)]
struct Failure {
    message: &'static str,
}

impl Printed {
    fn line(&self) -> String {
        serde_json::to_string(self).expect("a line")
    }
}

/// A first summon starts a thread with the card as Codex's developer instructions and the prompt on stdin, and names
/// the thread as the member's conversation. Breaks: send the card in the prompt, and each resume repeats it; miss
/// `thread.started`, and each summon opens a new thread.
#[test]
fn a_first_summon_starts_a_thread_on_the_card_and_names_it() {
    let installed = Installed::with(Host::Executable);
    installed.sign_in();
    let mut adapter = installed.adapter();
    assert_eq!(adapter.vendor(), Vendor::Codex);
    let turn = installed
        .turn(adapter.as_mut(), None, "run the probe command")
        .expect("a turn");
    let args = &turn.args;
    assert_eq!(&turn.turn.args[..2], ["exec", "--json"]);
    assert_eq!(args.last().map(String::as_str), Some("-"));
    assert!(!args.iter().any(|arg| arg == "resume"), "{args:?}");
    assert_eq!(
        turn.switches().developer_instructions.as_deref(),
        Some(CARD)
    );
    assert_eq!(turn.turn.stdin, b"run the probe command");
    assert_eq!(
        installed.run(adapter.as_mut(), &turn),
        [Got::Started(THREAD.to_owned()), Got::Ended(Ended::Done)]
    );
}

/// A later summon resumes the member's thread and sends no card: the thread keeps its own. Break: start a new thread
/// at each summon, and the member forgets its conversation.
#[test]
fn a_later_summon_resumes_the_same_thread() {
    let installed = Installed::with(Host::Executable);
    installed.sign_in();
    let mut adapter = installed.adapter();
    installed.summon(adapter.as_mut(), None, "run the probe command");
    let turn = installed
        .turn(adapter.as_mut(), Some(THREAD), "second prompt")
        .expect("a turn");
    let args = &turn.args;
    assert_eq!(&args[args.len() - 3..], ["resume", THREAD, "-"]);
    assert_eq!(turn.switches().developer_instructions, None);
    assert_eq!(
        installed.run(adapter.as_mut(), &turn),
        [Got::Started(THREAD.to_owned()), Got::Ended(Ended::Done)]
    );
}

#[test]
fn a_finished_turn_counts_its_whole_thread_with_the_cached_input_apart() {
    // The mock model answers each call with 1,234 input tokens, 200 of them cached, and 56 of output: two calls in the
    // first turn, one in the turn that resumes it.
    let adapter = Installed::with(Host::Executable).adapter();
    for (file, calls) in [("new-thread.jsonl", 2), ("resume.jsonl", 3)] {
        assert_eq!(
            adapter.count(file),
            [Counted::Conversation(CliTokens {
                input: calls * 1034,
                cache_read: calls * 200,
                output: calls * 56,
            })],
            "{file}"
        );
    }
}

/// A thread Codex no longer has is reported lost, so the launcher drops it and starts a new one. Break: read it as a
/// failed turn, and the launcher resumes the dead thread until its crash-loop stop halts the member.
#[test]
fn a_lost_thread_is_reported_lost() {
    let installed = Installed::with(Host::Executable);
    installed.sign_in();
    let mut adapter = installed.adapter();
    assert_eq!(
        installed.summon(adapter.as_mut(), Some(LOST), "next"),
        [Got::Lost]
    );
}

/// With no sign-in in Codex's home, the member halts before Codex runs, naming the owner's step, and the home is ready
/// for it. Breaks: run exec anyway, and each summon fails "Not logged in" until the crash-loop stop, whose notice
/// names no step; make no home, and `codex login` refuses a `CODEX_HOME` that does not exist.
#[test]
fn no_sign_in_halts_the_member_with_the_owner_s_step() {
    let installed = Installed::with(Host::Executable);
    let mut adapter = installed.adapter();
    let refused = installed
        .turn(adapter.as_mut(), None, "go")
        .expect_err("a halt");
    let AdapterError::SignIn { vendor, why } = refused else {
        panic!("not a sign-in refusal: {refused:?}")
    };
    assert_eq!(vendor, Vendor::Codex);
    assert!(
        why.contains("`co harness cli amber-1 -- login --device-auth`"),
        "{why}"
    );
    let mode = fs::metadata(installed.home())
        .expect("Codex's home")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
}

/// A usage limit ends the turn limited, with no reset time, since Codex names it only in local-time text. Break: read
/// it as a failed turn, and the launcher counts the member's spent plan toward its crash loop.
#[test]
fn a_usage_limit_ends_the_turn_limited() {
    let installed = Installed::with(Host::Executable);
    installed.sign_in();
    let mut adapter = installed.adapter();
    installed.summon(adapter.as_mut(), None, "run the probe command");
    let got = installed.summon(adapter.as_mut(), Some(THREAD), "please hit-limit now");
    let [
        Got::Started(thread),
        Got::Unread(_),
        Got::Ended(Ended::Limited {
            error,
            refresh: None,
        }),
    ] = got.as_slice()
    else {
        panic!("not a limited turn: {got:?}")
    };
    assert_eq!(thread, THREAD);
    assert!(error.contains("hit your usage limit"), "{error}");
}

/// Any other failed turn ends failed with Codex's message. Break: read every failure as the limit, and a broken
/// stream pauses the member as if its plan were spent.
#[test]
fn another_failed_turn_ends_failed_with_codex_s_message() {
    let installed = Installed::with(Host::Executable);
    let mut adapter = installed.adapter();
    let failed = Printed::TurnFailed {
        error: Failure {
            message: "stream disconnected before completion",
        },
    };
    assert_eq!(
        adapter.heard(Output::Stdout, &failed.line()).map(Got::of),
        Some(Got::Ended(Ended::Failed(
            "stream disconnected before completion".to_owned()
        )))
    );
}

/// A missing code-mode host refuses the adapter, naming the file. Break: start Codex anyway, and the member's turns
/// run no command.
#[test]
fn a_missing_code_mode_host_is_refused_by_its_path() {
    for host in [Host::Missing, Host::Unexecutable, Host::Folder] {
        let installed = Installed::with(host);
        let refused = Vendor::Codex
            .adapter(installed.install())
            .err()
            .expect("a refusal");
        let AdapterError::Missing { vendor, path } = refused else {
            panic!("{host:?}: not a missing file: {refused:?}")
        };
        let expected = installed
            .opt()
            .canonicalize()
            .expect("the install")
            .join(HOST);
        assert_eq!((vendor, path), (Vendor::Codex, expected), "{host:?}");
    }
}

/// The switches run the member with no sandbox or approval of Codex's own, keep the sign-in in Codex's home, turn off what
/// reaches out and the tools its work does not need, look for no settings above the work folder, and pass no credential
/// variable to the member's commands. Breaks: drop a switch, and Codex sends analytics or update checks, keeps the sign-in
/// in the keychain, or offers web search, agents of its own, goals or its image tools; inherit every variable, and a command
/// reads a token from the environment.
#[test]
fn the_switches_turn_off_what_reaches_out_and_pass_no_credential_variable() {
    let installed = Installed::with(Host::Executable);
    installed.sign_in();
    let mut adapter = installed.adapter();
    let turn = installed
        .turn(adapter.as_mut(), None, "go")
        .expect("a turn");
    let args = &turn.args;
    let executable = installed
        .opt()
        .canonicalize()
        .expect("the install")
        .join("codex");
    assert_eq!(adapter.program().path(), executable);
    assert!(
        args.windows(2).any(|pair| pair == ["-m", MODEL]),
        "{args:?}"
    );
    assert!(
        args.iter().any(|arg| arg == "--skip-git-repo-check"),
        "{args:?}"
    );
    let switches = turn.switches();
    assert_eq!(
        (
            switches.sandbox_mode.as_str(),
            switches.approval_policy.as_str()
        ),
        ("danger-full-access", "never")
    );
    assert_eq!(switches.cli_auth_credentials_store, "file");
    assert_eq!(
        (
            switches.project_doc_max_bytes,
            switches.check_for_update_on_startup
        ),
        (0, false)
    );
    assert_eq!(switches.project_root_markers, [""; 0]);
    assert_eq!(
        (switches.analytics, switches.feedback),
        (Enabled { enabled: false }, Enabled { enabled: false })
    );
    let none = "none".to_owned();
    assert_eq!(
        switches.otel,
        Otel {
            exporter: none.clone(),
            metrics_exporter: none.clone(),
            trace_exporter: none
        }
    );
    assert_eq!(
        switches.features,
        Features {
            apps: false,
            plugins: false,
            memories: false,
            view_image: false,
            image_generation: false,
            goals: false,
            hooks: true
        }
    );
    assert_eq!(switches.web_search, "disabled");
    assert_eq!(switches.agents, Enabled { enabled: false });
    assert_eq!(switches.shell_environment_policy.inherit, "all");
    for name in [
        "*KEY*",
        "*SECRET*",
        "*TOKEN*",
        "*PASSWORD*",
        "*CREDENTIAL*",
        "*AUTH*",
    ] {
        assert!(
            switches
                .shell_environment_policy
                .exclude
                .iter()
                .any(|excluded| excluded == name),
            "{name}"
        );
    }
}

/// Breaks: leave out or change one of the hook's parts. `examples/patch_tool.rs` tries them with the real release.
#[test]
fn the_patch_tool_is_off_at_each_start_and_a_member_changes_files_by_commands() {
    let installed = Installed::with(Host::Executable);
    installed.sign_in();
    let mut adapter = installed.adapter();
    installed.summon(adapter.as_mut(), None, "run the probe command");
    for conversation in [None, Some(THREAD)] {
        let turn = installed
            .turn(adapter.as_mut(), conversation, "go")
            .expect("a turn");
        let switches = turn.switches();
        assert!(switches.features.hooks, "{conversation:?}");
        let hook = Hook {
            r#type: "command".to_owned(),
            command:
                "echo 'The patch tool is off: change files by commands.' >&2; exit 2"
                    .to_owned(),
            on_failure: "block".to_owned(),
        };
        let known = Known {
            enabled: true,
            trusted_hash:
                "sha256:257bdb767d08950bde45376c075a4280f4ee85392a18384fd692aff183ed775c"
                    .to_owned(),
        };
        let key = "/<session-flags>/config.toml:pre_tool_use:0:0".to_owned();
        assert_eq!(
            switches.hooks,
            Hooks {
                pre_tool_use: vec![Matched {
                    matcher: "^apply_patch$".to_owned(),
                    hooks: vec![hook],
                }],
                state: BTreeMap::from([(key, known)]),
            },
            "{conversation:?}"
        );
        let bypass = |arg: &String| arg.contains("bypass");
        assert!(!turn.args.iter().any(bypass), "{:?}", turn.args);
    }
}

/// Breaks: start whatever release stands at the path, for a turn or for a read of the usage.
#[test]
fn a_release_that_the_adapter_was_not_tried_with_halts_the_member() {
    let installed = Installed::with(Host::Executable);
    installed.sign_in();
    installed
        .opt()
        .join("codex")
        .script("#!/bin/sh\necho codex-cli 0.178.0\n")
        .expect("another release");
    let mut adapter = installed.adapter();

    let refused = adapter
        .setup(&card(), &installed.user())
        .expect_err("another release");

    assert!(
        matches!(refused, AdapterError::Version { .. }),
        "{refused:?}"
    );
    let why = "codex reports codex-cli 0.178.0, and its adapter was tried with codex-cli 0.177.4 alone";
    assert_eq!(refused.to_string(), why);
    let read = adapter.usage().read(&installed.user(), &adapter.env());
    assert!(
        matches!(read, Err(AdapterError::Version { .. })),
        "{read:?}"
    );
}

/// Breaks: follow a link to Codex's home or to the launcher's folder, and the folder that it leads to is closed to others.
#[test]
fn a_link_in_the_place_of_codex_s_home_or_above_it_is_refused_and_its_folder_stays_as_it_is()
 {
    for above in [false, true] {
        let installed = Installed::with(Host::Executable);
        let mut adapter = installed.adapter();
        let theirs = installed.root.path().join("theirs");
        fs::create_dir_all(theirs.join(HOME)).expect("a folder outside");
        let (link, kept) = match above {
            true => (installed.launcher(), theirs.join(HOME)),
            false => (installed.home(), theirs.clone()),
        };
        if above {
            fs::remove_dir(&link).expect("the launcher's folder goes");
        }
        fs::set_permissions(&kept, Permissions::from_mode(0o755)).expect("its mode");
        symlink(&theirs, &link).expect("a link");

        let refused = adapter
            .setup(&card(), &installed.user())
            .expect_err("a link is refused");

        assert!(refused.to_string().contains("a link"), "{refused}");
        let mode = fs::metadata(&kept)
            .expect("the folder outside")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755, "a link above Codex's home: {above}");
    }
}

/// Setup keeps Codex's home private and writes nothing in it: the sign-in there stays Codex's own. Breaks: leave the
/// home as `codex login` made it, and other users read the refresh token; write a setup file there, and the launcher
/// touches the folder it must never open.
#[test]
fn setup_keeps_codex_s_home_private_and_writes_nothing_in_it() {
    let installed = Installed::with(Host::Executable);
    installed.sign_in();
    let mut adapter = installed.adapter();
    assert_eq!(
        adapter.setup(&card(), &installed.user()).expect("a setup"),
        []
    );
    let mode = fs::metadata(installed.home())
        .expect("Codex's home")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
    let names: Vec<_> = fs::read_dir(installed.home())
        .expect("Codex's home")
        .map(|e| e.expect("an entry").file_name())
        .collect();
    assert_eq!(names, ["auth.json"]);
    assert_eq!(
        fs::read_to_string(installed.home().join("auth.json")).expect("the sign-in"),
        "{\"kept\": true}"
    );
    let home = installed.home().display().to_string();
    assert!(
        adapter.env().contains(&("CODEX_HOME", home)),
        "{:?}",
        adapter.env()
    );
}

/// A line the adapter cannot read reaches the launcher's log; Codex's progress and its notes on stderr mean nothing
/// to it. Break: drop an unread line, and launcher.log shows nothing while Codex prints a panic.
#[test]
fn a_line_the_adapter_does_not_read_reaches_the_launcher_s_log() {
    let installed = Installed::with(Host::Executable);
    let mut adapter = installed.adapter();
    let panicked = "thread 'main' panicked at core/src/client.rs";
    assert_eq!(
        adapter.heard(Output::Stdout, panicked).map(Got::of),
        Some(Got::Unread(panicked.to_owned()))
    );
    for quiet in [
        "",
        &Printed::TurnStarted.line(),
        &Printed::ItemCompleted.line(),
    ] {
        assert_eq!(
            adapter.heard(Output::Stdout, quiet).map(Got::of),
            None,
            "{quiet}"
        );
    }
    assert_eq!(
        adapter
            .heard(Output::Stderr, "Reading additional input from stdin...")
            .map(Got::of),
        None
    );
}

#[test]
fn a_usage_read_asks_codexs_app_server_for_the_plans_limits_past_its_notices() {
    let installed = Installed::with(Host::Executable);
    installed.sign_in();
    let adapter = installed.adapter();

    let read = adapter
        .usage()
        .read(&installed.user(), &adapter.env())
        .expect("the usage");

    let limit = |window, used, reset| PlanLimit {
        group: String::new(),
        window,
        used,
        reset: Some(Timestamp::from_second(reset).expect("a time")),
    };
    assert_eq!(
        read.limits,
        [
            limit(LimitWindow::FiveHours, 0.12, 1_797_465_600),
            limit(LimitWindow::Week, 0.4, 1_797_811_200),
        ]
    );
}

#[test]
fn a_usage_read_of_a_codex_with_no_sign_in_fails() {
    let installed = Installed::with(Host::Executable);
    let adapter = installed.adapter();

    let read = adapter.usage().read(&installed.user(), &adapter.env());

    assert!(
        matches!(
            read,
            Err(AdapterError::Usage {
                vendor: Vendor::Codex,
                ..
            })
        ),
        "{read:?}"
    );
}
