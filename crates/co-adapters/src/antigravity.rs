//! Google's Antigravity CLI, `agy`, as a company member: one headless `agy` per summon, which reads the summon's
//! prompt as one stream-json line, starts a conversation as the member's main agent or resumes the member's, runs the
//! turn with every tool call approved, and exits. agy keeps its sign-in and its conversations under `.gemini` in the
//! CLI's home; the adapter writes the member's agent there and the settings it runs on.

use std::{
    path::{
        Path,
        PathBuf,
    },
    sync::LazyLock,
};

use co_core::{
    CliTokens,
    LimitWindow,
    PlanLimit,
    company::OWNER,
    pattern,
};
use jiff::Timestamp;
use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
};
use yaml_rust2::{
    Yaml,
    YamlEmitter,
    yaml::Hash,
};

use crate::{
    Adapter,
    AdapterError,
    Card,
    Conversation,
    Counted,
    Ended,
    Guarding,
    Heard,
    Install,
    Output,
    Turn,
    Vendor,
    Written,
    program::Program,
    usage::{
        ReadUsage,
        USAGE_WITHIN,
        UsageRead,
    },
};

/// The folder of agy's agents under the CLI's home: the member's card is the main agent there, named by its role.
const AGENTS: &str = ".gemini/config/agents";

/// The folder under the CLI's home agy reads skills from.
const SKILLS: &str = ".gemini/config/skills";

/// agy's settings.
const SETTINGS: &str = ".gemini/antigravity-cli/settings.json";

/// The shell startup file under the CLI's home: its one line, from the settings, clears the CLI's own variables from
/// each shell it opens for a command, so no command it runs keeps them.
const ENV_FILE: &str = ".zshenv";

/// The main agent's tools: an agent file that names none gets a small read-only set, with no command to run. Each file goes
/// through a command, since the lock can't tell a tool that agy runs in its own process from agy itself.
const TOOLS: [&str; 1] = ["run_command"];

/// How agy 1.5.30, the release `build/harness.toml` pins, starts its stderr line when it holds no sign-in, or did not
/// get to check it in time. A new release is recorded again (`tests/antigravity/RECORDING.md`), and the tests show a
/// change to this text.
const SIGNED_OUT: &str = "Error: authentication required.";

/// How `antigravity login --status` starts its stderr line when it finds no sign-in. It exits 1 for any trouble.
const NO_SIGN_IN: &[u8] = b"Error: not signed in";

/// How a turn's error reads when the conversation the summon resumes is gone, around the conversation's id.
const NO_CONVERSATION: (&str, &str) = ("conversation \"", "\" not found");

/// The status of a turn that ended as the member finished it.
const SUCCESS: &str = "SUCCESS";

/// The state of a step that is over.
const DONE: &str = "DONE";

/// Words of a turn's error that mean the plan's usage limit refused it.
static LIMITED: LazyLock<Regex> =
    pattern!(r"(?i)quota|rate.?limit|usage limit|exhausted|\b429\b");

/// agy's settings, by the keys of its CLI reference: its own terminal sandbox off, as the Claude members run, and AI
/// credits off, so a spent plan stops the member instead of billing the owner.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    enable_terminal_sandbox: bool,
    use_g1_credits: bool,
}

/// One stdin line of `--input-format stream-json`: a prompt from the user.
#[derive(Serialize)]
struct Prompt<'a> {
    message: Content<'a>,
    event: &'static str,
}

#[derive(Serialize)]
struct Content<'a> {
    content: &'a str,
}

/// A line `--output-format stream-json` prints, by its `event`.
#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Event {
    /// The conversation the turn runs on.
    Init { conversation_id: String },
    /// The turn's end.
    Result { result: TurnResult },
    /// A step of the turn: the member's text, a tool call.
    #[serde(other)]
    Progress,
}

/// How a turn ended: its `status` and, unless it succeeded, its error.
#[derive(Deserialize)]
struct TurnResult {
    status: String,
    #[serde(default)]
    error: String,
}

impl TurnResult {
    fn heard(self) -> Heard {
        let TurnResult { status, error } = self;
        if status == SUCCESS {
            return Heard::Ended(Ended::Done);
        }
        if error.starts_with(NO_CONVERSATION.0) && error.ends_with(NO_CONVERSATION.1) {
            return Heard::Lost;
        }
        if LIMITED.is_match(&error) {
            return Heard::Ended(Ended::Limited {
                error,
                refresh: None,
            });
        }
        if error.is_empty() {
            return Heard::Ended(Ended::Failed(format!("the turn ended {status}")));
        }
        Heard::Ended(Ended::Failed(error))
    }
}

/// What a line `--output-format stream-json` prints counts. A `result` counts the whole conversation once more, and
/// is left out.
#[derive(Deserialize)]
struct Count {
    step_update: Option<Step>,
}

/// A step of the turn; its `state` turns [`DONE`] once, and a model call's step names its tokens then.
#[derive(Deserialize)]
struct Step {
    state: String,
    usage: Option<CallUsage>,
}

/// One model call's tokens: the input without its cached part, the output with the thinking.
#[derive(Deserialize)]
struct CallUsage {
    input_tokens: u64,
    cache_read_tokens: u64,
    output_tokens: u64,
}

/// What `agy usage --json` prints: the command's data holds each model group's limits.
#[derive(Deserialize)]
struct UsageOutput {
    command: UsageCommand,
}

#[derive(Deserialize)]
struct UsageCommand {
    data: UsageData,
}

#[derive(Deserialize)]
struct UsageData {
    #[serde(default)]
    groups: Vec<Group>,
}

/// Models that share their limits, as the plan groups them, such as "Gemini Models".
#[derive(Deserialize)]
struct Group {
    #[serde(default)]
    name: String,
    #[serde(default)]
    buckets: Vec<Bucket>,
}

/// One limit of a group: its window, `5h` or `weekly`, the share of it left, and its reset. A spent weekly limit
/// turns the group's 5-hour limit off.
#[derive(Deserialize)]
struct Bucket {
    #[serde(default)]
    window: String,
    #[serde(default)]
    disabled: bool,
    remaining_fraction: Option<f64>,
    reset_time: Option<String>,
}

impl Bucket {
    /// The limit it states over `group`; none for a limit turned off, a window a plan line has no place for, or no
    /// share.
    fn limit(&self, group: &str) -> Option<PlanLimit> {
        if self.disabled {
            return None;
        }
        let window = match self.window.as_str() {
            "5h" => LimitWindow::FiveHours,
            "weekly" => LimitWindow::Week,
            _ => return None,
        };
        Some(PlanLimit {
            group: group.to_owned(),
            window,
            used: 1.0 - self.remaining_fraction?,
            reset: self
                .reset_time
                .as_deref()
                .and_then(|reset| reset.parse::<Timestamp>().ok()),
        })
    }
}

/// agy's report of its plan's usage: `agy usage --json`.
pub struct AgyUsage {
    program: Program,
}

impl AgyUsage {
    /// Each model group's 5-hour and weekly limits in `answer`, as agy lists them.
    pub fn limits(answer: &str) -> Result<Vec<PlanLimit>, serde_json::Error> {
        let output: UsageOutput = serde_json::from_str(answer)?;
        Ok(output
            .command
            .data
            .groups
            .iter()
            .flat_map(|group| {
                group
                    .buckets
                    .iter()
                    .filter_map(|bucket| bucket.limit(&group.name))
            })
            .collect())
    }
}

impl ReadUsage for AgyUsage {
    fn read(
        &self,
        home: &Path,
        env: &[(&'static str, String)],
    ) -> Result<UsageRead, AdapterError> {
        let args = ["usage", "--json"].map(str::to_owned);
        let ran = |source| AdapterError::Run {
            vendor: Vendor::Antigravity,
            source,
        };
        let start = self.program.start(Vendor::Antigravity, &args, home, env)?;
        let done = self
            .program
            .answers(start, USAGE_WITHIN)
            .and_then(|done| done.checked())
            .map_err(ran)?;
        let answer = String::from_utf8_lossy(&done.stdout).trim().to_owned();
        let limits = AgyUsage::limits(&answer).map_err(|error| AdapterError::Usage {
            vendor: Vendor::Antigravity,
            why: error.into(),
        })?;
        Ok(UsageRead { limits, answer })
    }
}

/// agy at its install.
struct Antigravity {
    program: Program,
    model: String,
    /// How its on-machine service is checked, and the line that clears its variables from a command.
    guard: Guarding,
}

impl Antigravity {
    fn of(install: Install) -> Result<Antigravity, AdapterError> {
        install.stands(Vendor::Antigravity)?;
        // agy serves on this machine, so its settings must say how its service is checked, or it does not start.
        let guard =
            install
                .guard
                .filter(Guarding::stands)
                .ok_or(AdapterError::Service {
                    vendor: Vendor::Antigravity,
                })?;
        Ok(Antigravity {
            program: install.program,
            model: install.model,
            guard,
        })
    }
}

/// The front matter of a member's main agent file.
struct FrontMatter<'c> {
    /// The card it carries.
    card: &'c Card,
}

impl FrontMatter<'_> {
    /// The front matter as YAML: the agent's name is the member's role.
    fn yaml(&self) -> Yaml {
        let text = |value: String| Yaml::String(value);
        let mut fields = Hash::new();
        fields.insert(text("name".into()), text(self.card.role.clone()));
        let description = format!("{}, the company's {}", self.card.name, self.card.role);
        fields.insert(text("description".into()), text(description));
        fields.insert(text("mainAgent".into()), Yaml::Boolean(true));
        let tools = TOOLS.iter().map(|tool| text((*tool).to_owned())).collect();
        fields.insert(text("tools".into()), Yaml::Array(tools));
        Yaml::Hash(fields)
    }

    /// The agent file: the front matter between `---` lines, then the card.
    fn file(&self) -> Result<String, AdapterError> {
        let mut out = String::new();
        YamlEmitter::new(&mut out)
            .dump(&self.yaml())
            .map_err(|error| self.refused(error.to_string()))?;
        Ok(format!("{out}\n---\n{}", self.card.text))
    }

    /// The agent file's path under the CLI's home, named by the role; none for a role that is not one plain name.
    fn path(&self) -> Result<PathBuf, AdapterError> {
        let role = &self.card.role;
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if role.is_empty() || !role.chars().all(plain) {
            return Err(self.refused("a role is letters, digits, `-` and `_`".to_owned()));
        }
        Ok(Path::new(AGENTS).join(format!("{role}.md")))
    }

    /// The refusal to write the card's agent file, for `why`.
    fn refused(&self, why: String) -> AdapterError {
        AdapterError::AgentFile {
            role: self.card.role.clone(),
            why,
        }
    }
}

/// The adapter that runs the CLI `install` names.
pub fn adapter(install: Install) -> Result<Box<dyn Adapter>, AdapterError> {
    Ok(Box::new(Antigravity::of(install)?))
}

impl Adapter for Antigravity {
    fn vendor(&self) -> Vendor {
        Vendor::Antigravity
    }

    fn program(&self) -> &Program {
        &self.program
    }

    /// The release that runs stays the one installed, and agy keeps its sign-in in a file in place of the keychain, which
    /// it does where it finds itself in a session over ssh.
    fn env(&self) -> Vec<(&'static str, String)> {
        vec![
            ("AGY_CLI_DISABLE_AUTO_UPDATE", "true".to_owned()),
            ("SSH_TTY", "file".to_owned()),
        ]
    }

    /// The whole agent file: agy reads it, with the list of tools, on a new conversation alone.
    fn binds(&self, card: &Card) -> Result<String, AdapterError> {
        FrontMatter { card }.file()
    }

    fn setup(&mut self, card: &Card, _home: &Path) -> Result<Vec<Written>, AdapterError> {
        let agent = FrontMatter { card };
        let settings = Settings {
            enable_terminal_sandbox: false,
            use_g1_credits: false,
        };
        #[expect(clippy::expect_used, reason = "two booleans always serialize")]
        let settings =
            serde_json::to_string_pretty(&settings).expect("two booleans serialize");
        let mut written = vec![
            Written {
                path: agent.path()?,
                text: agent.file()?,
            },
            Written {
                path: PathBuf::from(SETTINGS),
                text: settings + "\n",
            },
        ];
        written.extend(self.before_start());
        Ok(written)
    }

    fn before_start(&self) -> Vec<Written> {
        vec![Written {
            path: PathBuf::from(ENV_FILE),
            text: format!("{}\n", self.guard.clear.trim_end()),
        }]
    }

    fn guard(&self) -> Option<Guarding> {
        Some(self.guard.clone())
    }

    /// By `antigravity login --status`.
    fn signed_in(&self, card: &Card, home: &Path) -> Result<(), AdapterError> {
        let status = ["login", "--status"].map(str::to_owned);
        let asked = (&self.program, status.as_slice());
        Vendor::Antigravity.check_sign_in(asked, home, &self.env(), |done| {
            done.stderr.starts_with(NO_SIGN_IN).then(|| {
                format!(
                    "is missing: the member needs `co harness cli {} -- login`, which {OWNER} runs in a terminal",
                    card.name
                )
            })
        })
    }

    fn skills(&self) -> PathBuf {
        PathBuf::from(SKILLS)
    }

    /// agy reads `--agent` on a new conversation only: a resumed one keeps the agent, and the card, it started on.
    fn turn(
        &mut self,
        card: &Card,
        conversation: Option<&Conversation>,
        prompt: &str,
    ) -> Result<Turn, AdapterError> {
        let mut args: Vec<String> = Vec::new();
        if let Some(conversation) = conversation {
            args.extend(["--conversation".to_owned(), conversation.0.clone()]);
        }
        args.extend(
            [
                "--agent",
                card.role.as_str(),
                "--model",
                self.model.as_str(),
                "--mode",
                "accept-edits",
                "--dangerously-skip-permissions",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
            ]
            .map(str::to_owned),
        );
        let line = Prompt {
            message: Content { content: prompt },
            event: "user",
        };
        #[expect(clippy::expect_used, reason = "a struct of strings always serializes")]
        let mut stdin =
            serde_json::to_vec(&line).expect("a struct of strings serializes");
        stdin.push(b'\n');
        Ok(Turn { args, stdin })
    }

    fn heard(&mut self, from: Output, line: &str) -> Option<Heard> {
        match from {
            Output::Stderr => line.starts_with(SIGNED_OUT).then_some(Heard::SignedOut),
            Output::Stdout => match serde_json::from_str::<Event>(line) {
                Ok(Event::Init { conversation_id }) if !conversation_id.is_empty() => {
                    Some(Heard::Started(Conversation(conversation_id)))
                }
                Ok(Event::Result { result }) => Some(result.heard()),
                Ok(Event::Init { .. } | Event::Progress) => None,
                Err(_) => Heard::unread(line),
            },
        }
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn counted(&self, line: &str) -> Option<Counted> {
        let Count { step_update } = serde_json::from_str(line).ok()?;
        let CallUsage {
            input_tokens,
            cache_read_tokens,
            output_tokens,
        } = step_update.filter(|step| step.state == DONE)?.usage?;
        Some(Counted::Call(CliTokens {
            input: input_tokens,
            cache_read: cache_read_tokens,
            output: output_tokens,
        }))
    }

    fn usage(&self) -> Box<dyn ReadUsage> {
        Box::new(AgyUsage {
            program: self.program.clone(),
        })
    }
}
