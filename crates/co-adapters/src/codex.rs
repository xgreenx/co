//! The Codex CLI as a company member: one `codex exec --json` per summon, which starts a thread on the member's card
//! or resumes the member's thread, runs the prompt it reads on stdin, and exits. Codex keeps its ChatGPT sign-in, its
//! threads and its logs in its home, the `codex` folder of the launcher's, and signs itself in and refreshes there;
//! the adapter reads no file in it.

use std::{
    fs,
    io::{
        self,
        ErrorKind,
    },
    os::unix::fs::PermissionsExt,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    CliTokens,
    company::OWNER,
};
use co_sys::PlainFolder;
use serde::Deserialize;

use crate::{
    Adapter,
    AdapterError,
    Card,
    Conversation,
    Counted,
    Ended,
    Heard,
    Install,
    Output,
    Turn,
    Vendor,
    Written,
    program::Program,
    usage::ReadUsage,
};

mod usage;

pub use usage::ServerUsage;

/// Codex's home, `CODEX_HOME`, in the launcher's folder.
pub const HOME: &str = "codex";

/// The program Codex runs each command through, beside its executable.
pub const HOST: &str = "codex-code-mode-host";

/// The folder under the CLI's home Codex reads skills from.
const SKILLS: &str = ".agents/skills";

/// How a turn's error starts when the plan's usage limit refused it, as Codex 0.177.4 prints it, the release
/// `build/harness.toml` pins: it prints no code for it, and names the reset only in local-time text. A new release is
/// recorded again (`tests/codex/RECORDING.md`), and the tests show a change to this text.
const LIMIT: &str = "You\u{2019}ve hit your usage limit";

/// What Codex 0.177.4 prints on stderr when the thread a summon resumes is gone; recorded as [`LIMIT`] is.
const NO_THREAD: &str = "no rollout found for thread id";

/// What `codex --version` prints of the one release that starts. `examples/patch_tool.rs` has passed with it: another release
/// passes first, and takes its place here.
const RELEASE: &str = "codex-cli 0.177.4";

/// What answers Codex's own patch tool in its place.
const NO_PATCH: &str =
    "echo 'The patch tool is off: change files by commands.' >&2; exit 2";

/// Codex's name for the hook of [`SWITCHES`]: the first one of its event in the switches.
const NO_PATCH_KEY: &str = "/<session-flags>/config.toml:pre_tool_use:0:0";

/// Codex's hash of that hook. It changes with the hook's words; `hooks/list` of `codex app-server` names it as `currentHash`.
const NO_PATCH_HASH: &str =
    "sha256:257bdb767d08950bde45376c075a4280f4ee85392a18384fd692aff183ed775c";

/// The variables no command Codex runs inherits: the names a credential would carry.
const EXCLUDED: &[&str] = &[
    "*KEY*",
    "*SECRET*",
    "*TOKEN*",
    "*PASSWORD*",
    "*CREDENTIAL*",
    "*AUTH*",
];

/// Codex's settings at every start, each a `-c` switch: no sandbox or approval of its own, as the Claude members run; its
/// sign-in in a file of its home, not the keychain, so it reads and refreshes it in one place; no instructions from the work
/// folder's `AGENTS.md`, and no settings from a folder above; no reports, update checks or apps; no web search, agents of its
/// own, goals, image tools or patch tool; and no credential variable passed to the member's commands.
const SWITCHES: &[(&str, Setting)] = &[
    ("sandbox_mode", Setting::Text("danger-full-access")),
    ("approval_policy", Setting::Text("never")),
    ("cli_auth_credentials_store", Setting::Text("file")),
    ("project_doc_max_bytes", Setting::Count(0)),
    ("project_root_markers", Setting::Names(&[])),
    ("check_for_update_on_startup", Setting::Flag(false)),
    ("analytics.enabled", Setting::Flag(false)),
    ("feedback.enabled", Setting::Flag(false)),
    ("otel.exporter", Setting::Text("none")),
    ("otel.metrics_exporter", Setting::Text("none")),
    ("otel.trace_exporter", Setting::Text("none")),
    ("features.apps", Setting::Flag(false)),
    ("features.plugins", Setting::Flag(false)),
    ("features.memories", Setting::Flag(false)),
    ("features.view_image", Setting::Flag(false)),
    ("features.image_generation", Setting::Flag(false)),
    // A goal starts turns by itself; a summon is one.
    ("features.goals", Setting::Flag(false)),
    ("web_search", Setting::Text("disabled")),
    // Wins over the model's own entry and over a resumed thread, which `features.multi_agent` does not.
    ("agents.enabled", Setting::Flag(false)),
    ("features.hooks", Setting::Flag(true)),
    (
        "hooks.PreToolUse",
        Setting::List(&[Setting::Table(&[
            ("matcher", Setting::Text("^apply_patch$")),
            (
                "hooks",
                Setting::List(&[Setting::Table(&[
                    ("type", Setting::Text("command")),
                    ("command", Setting::Text(NO_PATCH)),
                    // The tool stays off where the command can't run.
                    ("onFailure", Setting::Text("block")),
                ])]),
            ),
        ])]),
    ),
    (
        "hooks.state",
        Setting::Table(&[(
            NO_PATCH_KEY,
            Setting::Table(&[
                ("enabled", Setting::Flag(true)),
                ("trusted_hash", Setting::Text(NO_PATCH_HASH)),
            ]),
        )]),
    ),
    ("shell_environment_policy.inherit", Setting::Text("all")),
    ("shell_environment_policy.exclude", Setting::Names(EXCLUDED)),
];

/// The value of one of Codex's settings.
#[derive(Clone, Copy, Debug)]
enum Setting {
    Text(&'static str),
    Flag(bool),
    Count(i64),
    Names(&'static [&'static str]),
    List(&'static [Setting]),
    Table(&'static [(&'static str, Setting)]),
}

impl Setting {
    fn value(self) -> toml::Value {
        match self {
            Setting::Text(text) => toml::Value::String(text.to_owned()),
            Setting::Flag(flag) => toml::Value::Boolean(flag),
            Setting::Count(count) => toml::Value::Integer(count),
            Setting::Names(names) => toml::Value::Array(
                names
                    .iter()
                    .map(|name| toml::Value::String((*name).to_owned()))
                    .collect(),
            ),
            Setting::List(items) => {
                toml::Value::Array(items.iter().map(|item| item.value()).collect())
            }
            Setting::Table(rows) => {
                let rows = rows.iter();
                let rows = rows.map(|(key, item)| ((*key).to_owned(), item.value()));
                toml::Value::Table(rows.collect())
            }
        }
    }
}

/// One `-c key=value` switch: the value in TOML, as Codex parses it.
struct Switch<'a>(&'a str, toml::Value);

impl Switch<'_> {
    fn of((key, setting): (&str, Setting)) -> Switch<'_> {
        Switch(key, setting.value())
    }

    fn args(&self) -> [String; 2] {
        ["-c".to_owned(), format!("{}={}", self.0, self.1)]
    }
}

/// The words that stand before those of every start: [`SWITCHES`].
pub(crate) fn standing() -> Vec<String> {
    let switches = SWITCHES.iter().map(|switch| Switch::of(*switch));
    switches.flat_map(|switch| switch.args()).collect()
}

/// A line `codex exec --json` prints, by its `type`.
#[derive(Deserialize)]
#[serde(tag = "type")]
enum Event {
    /// The thread the summon started or resumed.
    #[serde(rename = "thread.started")]
    ThreadStarted { thread_id: String },
    /// The turn ended as the member finished it.
    #[serde(rename = "turn.completed")]
    TurnCompleted {},
    /// The turn failed.
    #[serde(rename = "turn.failed")]
    TurnFailed { error: Failure },
    /// An error Codex reports before the turn's end says how it ended.
    #[serde(rename = "error")]
    Error {},
    /// The turn's progress: its start, its items.
    #[serde(other)]
    Progress,
}

/// What a line `codex exec --json` prints counts.
#[derive(Deserialize)]
#[serde(tag = "type")]
enum Count {
    /// A finished turn names what its thread used so far.
    #[serde(rename = "turn.completed")]
    Thread { usage: ThreadUsage },
    /// Every other line counts nothing.
    #[serde(other)]
    None,
}

/// A thread's tokens since it started, the turns before this process included.
#[derive(Deserialize)]
struct ThreadUsage {
    /// All input, the cached part included.
    input_tokens: u64,
    cached_input_tokens: u64,
    output_tokens: u64,
}

impl ThreadUsage {
    fn tokens(&self) -> Option<CliTokens> {
        Some(CliTokens {
            input: self.input_tokens.checked_sub(self.cached_input_tokens)?,
            cache_read: self.cached_input_tokens,
            output: self.output_tokens,
        })
    }
}

/// A failed turn's error.
#[derive(Deserialize)]
struct Failure {
    message: String,
}

impl Event {
    /// What the event, printed as `line`, means to the launcher.
    fn heard(self, line: &str) -> Option<Heard> {
        match self {
            Event::ThreadStarted { thread_id } => {
                Some(Heard::Started(Conversation(thread_id)))
            }
            Event::TurnCompleted {} => Some(Heard::Ended(Ended::Done)),
            Event::TurnFailed { error } if error.message.starts_with(LIMIT) => {
                Some(Heard::Ended(Ended::Limited {
                    error: error.message,
                    refresh: None,
                }))
            }
            Event::TurnFailed { error } => {
                Some(Heard::Ended(Ended::Failed(error.message)))
            }
            Event::Error {} => Some(Heard::Unread(line.to_owned())),
            Event::Progress => None,
        }
    }
}

impl Program {
    /// Whether it is the [`RELEASE`], by `codex --version`, under the lock as each start is.
    fn is_tried(
        &self,
        home: &Path,
        env: &[(&'static str, String)],
    ) -> Result<(), AdapterError> {
        let asked = ["--version".to_owned()];
        let done = self
            .start(Vendor::Codex, &asked, home, env)?
            .answers_unnoted(Vendor::STATUS_WITHIN)
            .and_then(|done| done.checked())
            .map_err(|source| AdapterError::Run {
                vendor: Vendor::Codex,
                source,
            })?;
        let found = String::from_utf8_lossy(&done.stdout).trim().to_owned();
        match found == RELEASE {
            true => Ok(()),
            false => Err(AdapterError::Version {
                vendor: Vendor::Codex,
                found,
                wanted: RELEASE,
            }),
        }
    }
}

/// Codex at its install, its home in the launcher's folder.
struct Codex {
    /// The program at its real path: Codex starts its code-mode host from the folder it runs from.
    program: Program,
    model: String,
    home: PathBuf,
}

impl Codex {
    /// The install, refused when no executable code-mode host sits beside the executable: Codex starts without one,
    /// and runs no command the member asks for.
    fn of(install: Install) -> Result<Codex, AdapterError> {
        install.no_service(Vendor::Codex)?;
        let unread = |source| AdapterError::Io {
            path: install.program.path().to_owned(),
            source,
        };
        let named = install.program.path();
        let executable = named.canonicalize().map_err(|source| match source.kind() {
            ErrorKind::NotFound => AdapterError::Missing {
                vendor: Vendor::Codex,
                path: named.to_owned(),
            },
            _ => unread(source),
        })?;
        let host = executable.with_file_name(HOST);
        let runs = fs::metadata(&host)
            .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0);
        if !runs {
            return Err(AdapterError::Missing {
                vendor: Vendor::Codex,
                path: host,
            });
        }
        if executable.to_str().is_none() {
            return Err(unread(io::Error::new(
                ErrorKind::InvalidData,
                "its path is not UTF-8",
            )));
        }
        Ok(Codex {
            program: install.program.at(executable),
            model: install.model,
            home: install.folder.join(HOME),
        })
    }
}

/// The adapter that runs the CLI `install` names.
pub fn adapter(install: Install) -> Result<Box<dyn Adapter>, AdapterError> {
    Ok(Box::new(Codex::of(install)?))
}

impl Adapter for Codex {
    fn vendor(&self) -> Vendor {
        Vendor::Codex
    }

    fn program(&self) -> &Program {
        &self.program
    }

    /// Codex's home, made private: `codex login` needs it to exist, and the sign-in it writes there is the member's. A link
    /// in its place, or in that of the launcher's folder, is refused.
    fn keep_home(&self) -> Result<(), AdapterError> {
        let launchers = self.home.ancestors().nth(2).unwrap_or(&self.home);
        let kept = || -> io::Result<()> {
            let below = self
                .home
                .strip_prefix(launchers)
                .map_err(io::Error::other)?;
            PlainFolder::made_below(launchers, below)?.close_to_others()
        };
        kept()
            .map_err(PlainFolder::explained)
            .map_err(|source| AdapterError::Io {
                path: self.home.clone(),
                source,
            })
    }

    fn tried(&self, home: &Path) -> Result<(), AdapterError> {
        self.program.is_tried(home, &self.env())
    }

    /// `RUST_LOG` bounds what Codex prints to stderr, the launcher's log.
    fn env(&self) -> Vec<(&'static str, String)> {
        vec![
            ("CODEX_HOME", self.home.display().to_string()),
            ("RUST_LOG", "warn".to_owned()),
            ("NO_COLOR", "1".to_owned()),
        ]
    }

    /// Codex reads the card from each new thread's switches, and keeps it in the thread: setup writes no file.
    fn setup(&mut self, card: &Card, home: &Path) -> Result<Vec<Written>, AdapterError> {
        self.keep_home()?;
        self.tried(home)?;
        self.signed_in(card, home)?;
        Ok(Vec::new())
    }

    /// By `codex login status`, run as the summons run it.
    fn signed_in(&self, card: &Card, home: &Path) -> Result<(), AdapterError> {
        let args = ["login", "status"].map(str::to_owned);
        Vendor::Codex.check_sign_in((&self.program, &args), home, &self.env(), |done| {
            (done.code == Some(1)).then(|| {
                format!(
                    "is missing: the member needs `co harness cli {} -- login --device-auth`, which {OWNER} runs \
                     in a terminal",
                    card.name
                )
            })
        })
    }

    fn skills(&self) -> PathBuf {
        PathBuf::from(SKILLS)
    }

    /// A new thread carries the card as Codex's developer instructions; a resumed one keeps the card it started on.
    fn turn(
        &mut self,
        card: &Card,
        conversation: Option<&Conversation>,
        prompt: &str,
    ) -> Result<Turn, AdapterError> {
        let mut args = vec![
            "exec".to_owned(),
            "--json".to_owned(),
            "--skip-git-repo-check".to_owned(),
            "-m".to_owned(),
            self.model.clone(),
        ];
        match conversation {
            None => args.extend(
                Switch(
                    "developer_instructions",
                    toml::Value::String(card.text.clone()),
                )
                .args(),
            ),
            Some(conversation) => {
                args.extend(["resume".to_owned(), conversation.0.clone()])
            }
        }
        args.push("-".to_owned());
        Ok(Turn {
            args,
            stdin: prompt.as_bytes().to_vec(),
        })
    }

    fn heard(&mut self, from: Output, line: &str) -> Option<Heard> {
        match from {
            Output::Stderr => line.contains(NO_THREAD).then_some(Heard::Lost),
            Output::Stdout => match serde_json::from_str::<Event>(line) {
                Ok(event) => event.heard(line),
                Err(_) => Heard::unread(line),
            },
        }
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn counted(&self, line: &str) -> Option<Counted> {
        match serde_json::from_str(line).ok()? {
            Count::Thread { usage } => usage.tokens().map(Counted::Conversation),
            Count::None => None,
        }
    }

    fn usage(&self) -> Box<dyn ReadUsage> {
        Box::new(ServerUsage {
            program: self.program.clone(),
        })
    }
}
