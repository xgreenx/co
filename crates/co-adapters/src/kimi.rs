//! Moonshot's Kimi Code CLI as a company member: one `kimi -p` per summon, which starts a session on the member's card
//! or resumes the member's session, runs the summon's prompt with every tool call allowed, and exits. Kimi keeps its
//! sign-in, its sessions and its settings in `.kimi-code` under the CLI's home; the adapter writes the card there and
//! reads which models the sign-in lists.

use std::{
    collections::BTreeMap,
    ffi::OsStr,
    io::{
        self,
        ErrorKind,
        Read as _,
    },
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    IfThere as _,
    company::OWNER,
};
use co_sys::PlainFolder;
use serde::{
    Deserialize,
    de::IgnoredAny,
};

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

pub use usage::WebUsage;

/// The member's card: Kimi puts it in place of its default main agent's prompt, in each session it starts.
const SYSTEM: &str = ".kimi-code/SYSTEM.md";

/// Kimi's own folder under the CLI's home.
const FOLDER: &str = ".kimi-code";

/// Kimi's settings in it, where its sign-in lists the account's models.
const CONFIG: &str = "config.toml";

/// The folder under the CLI's home Kimi reads skills from.
const SKILLS: &str = ".kimi-code/skills";

/// How Kimi 2.10.0, the release `build/harness.toml` pins, starts the stderr line of a prompt it could not run. A new
/// release is recorded again (`tests/kimi/RECORDING.md`), and the tests show a change to this text.
const FAILED: &str = "error: failed to run prompt: ";

/// How that line goes on when the session the summon resumes is gone, around the session's id.
const NO_SESSION: (&str, &str) = ("Session \"", "\" not found.");

/// The `error_name` of a model call Kimi tries again because the plan's usage limit refused it. The failure that
/// ends the turn names no cause, so the last retry before it says whether the limit ended it.
const RATE_LIMIT: &str = "rate_limit";

/// A line `kimi -p --output-format stream-json` prints with a `type`; the member's text and its tool calls carry none.
#[derive(Deserialize)]
#[serde(tag = "type")]
enum Meta {
    /// The session the turn ran on, printed once the turn ended as the member finished it.
    #[serde(rename = "session.resume_hint")]
    ResumeHint { session_id: String },
    /// A model call Kimi tries again, and why it failed.
    #[serde(rename = "turn.step.retrying")]
    Retrying {
        error_name: String,
        error_message: String,
    },
    /// Kimi's version, and any other kind.
    #[serde(other)]
    Other,
}

/// What the adapter reads of Kimi's settings: the models its sign-in lists, by name.
#[derive(Deserialize)]
struct SignedIn {
    #[serde(default)]
    models: BTreeMap<String, IgnoredAny>,
}

/// Kimi at its install.
struct Kimi {
    program: Program,
    model: String,
    /// Why the plan's usage limit refused the turn's last model call, while Kimi tries it again.
    limited: Option<String>,
}

impl Kimi {
    fn of(install: Install) -> Result<Kimi, AdapterError> {
        install.stands(Vendor::Kimi)?;
        install.no_service(Vendor::Kimi)?;
        Ok(Kimi {
            program: install.program,
            model: install.model,
            limited: None,
        })
    }

    /// Kimi's settings in `home`; none where there are none. Kimi's commands write beside them, so no link is followed below
    /// the launcher's folder.
    fn settings(home: &Path) -> io::Result<Option<String>> {
        let (launcher, name) = home
            .parent()
            .zip(home.file_name())
            .ok_or_else(|| io::Error::other("the home has no folder above it"))?;
        let Some(folder) =
            PlainFolder::below(launcher, &Path::new(name).join(FOLDER)).if_there()?
        else {
            return Ok(None);
        };
        let Some(file) = folder.open_plain(OsStr::new(CONFIG)).if_there()? else {
            return Ok(None);
        };
        let mut file =
            file.ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "no plain file"))?;
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        Ok(Some(text))
    }

    /// What the rest of a [`FAILED`] line means: a lost session, a turn the usage limit refused, or a failed turn.
    fn failed(&mut self, failure: &str) -> Heard {
        if failure.starts_with(NO_SESSION.0) && failure.ends_with(NO_SESSION.1) {
            return Heard::Lost;
        }
        match self.limited.take() {
            Some(error) => Heard::Ended(Ended::Limited {
                error,
                refresh: None,
            }),
            None => Heard::Ended(Ended::Failed(failure.to_owned())),
        }
    }
}

/// The adapter that runs the CLI `install` names.
pub fn adapter(install: Install) -> Result<Box<dyn Adapter>, AdapterError> {
    Ok(Box::new(Kimi::of(install)?))
}

impl Adapter for Kimi {
    fn vendor(&self) -> Vendor {
        Vendor::Kimi
    }

    fn program(&self) -> &Program {
        &self.program
    }

    /// No telemetry, and no update an interactive run staged: the release that runs stays the one installed.
    fn env(&self) -> Vec<(&'static str, String)> {
        vec![
            ("KIMI_DISABLE_TELEMETRY", "1".to_owned()),
            ("KIMI_CODE_NO_AUTO_UPDATE", "1".to_owned()),
        ]
    }

    fn setup(&mut self, card: &Card, home: &Path) -> Result<Vec<Written>, AdapterError> {
        self.signed_in(card, home)?;
        Ok(vec![Written {
            path: PathBuf::from(SYSTEM),
            text: card.text.clone(),
        }])
    }

    /// By Kimi's own file, which has to list the adapter's model too.
    fn signed_in(&self, card: &Card, home: &Path) -> Result<(), AdapterError> {
        let path = home.join(FOLDER).join(CONFIG);
        let step = format!(
            "the member needs `co harness cli {} -- login`, which {OWNER} runs in a terminal",
            card.name
        );
        let text = match Kimi::settings(home).map_err(PlainFolder::explained) {
            Ok(Some(text)) => text,
            Ok(None) => {
                return Err(AdapterError::SignIn {
                    vendor: Vendor::Kimi,
                    why: format!("is missing: {step}"),
                });
            }
            Err(source) => return Err(AdapterError::Io { path, source }),
        };
        // toml's own text quotes the line it failed on, and the file holds the providers' keys too: the halt names
        // only the line's number.
        let signed: SignedIn = toml::from_str(&text).map_err(|error| {
            let line = error
                .span()
                .and_then(|span| text.as_bytes().get(..span.start))
                .map(|before| before.iter().filter(|byte| **byte == b'\n').count() + 1);
            let why = line.map_or_else(
                || "does not parse as TOML".to_owned(),
                |line| format!("does not parse as TOML at line {line}"),
            );
            AdapterError::Io {
                path,
                source: io::Error::new(ErrorKind::InvalidData, why),
            }
        })?;
        if signed.models.contains_key(&self.model) {
            return Ok(());
        }
        let listed: Vec<&str> = signed.models.keys().map(String::as_str).collect();
        Err(AdapterError::SignIn {
            vendor: Vendor::Kimi,
            why: format!(
                "lists no model {} (it lists {}): {step}, or [launcher.adapter.kimi] model in build/harness.toml set \
                 to one it lists",
                self.model,
                if listed.is_empty() {
                    "none".to_owned()
                } else {
                    listed.join(", ")
                }
            ),
        })
    }

    fn skills(&self) -> PathBuf {
        PathBuf::from(SKILLS)
    }

    /// Kimi's print mode asks nothing before a tool call. A resumed session keeps the card it started on.
    fn turn(
        &mut self,
        _card: &Card,
        conversation: Option<&Conversation>,
        prompt: &str,
    ) -> Result<Turn, AdapterError> {
        self.limited = None;
        let mut args: Vec<String> = vec![
            "--output-format".to_owned(),
            "stream-json".to_owned(),
            "-m".to_owned(),
            self.model.clone(),
        ];
        if let Some(conversation) = conversation {
            args.extend(["-S".to_owned(), conversation.0.clone()]);
        }
        args.extend(["-p".to_owned(), prompt.to_owned()]);
        Ok(Turn {
            args,
            stdin: Vec::new(),
        })
    }

    fn heard(&mut self, from: Output, line: &str) -> Option<Heard> {
        match from {
            Output::Stderr => line
                .strip_prefix(FAILED)
                .map(|failure| self.failed(failure)),
            Output::Stdout => match serde_json::from_str::<Meta>(line) {
                Ok(Meta::ResumeHint { session_id }) => {
                    Some(Heard::Finished(Conversation(session_id)))
                }
                Ok(Meta::Retrying {
                    error_name,
                    error_message,
                }) => {
                    self.limited = (error_name == RATE_LIMIT).then_some(error_message);
                    None
                }
                Ok(Meta::Other) => None,
                Err(_) if serde_json::from_str::<IgnoredAny>(line).is_ok() => None,
                Err(_) => Heard::unread(line),
            },
        }
    }

    fn model(&self) -> &str {
        &self.model
    }

    /// Kimi's print mode prints no count. Its session's `wire.jsonl` holds one for each call.
    fn counted(&self, _line: &str) -> Option<Counted> {
        None
    }

    fn usage(&self) -> Box<dyn ReadUsage> {
        Box::new(WebUsage {
            program: self.program.clone(),
        })
    }
}
