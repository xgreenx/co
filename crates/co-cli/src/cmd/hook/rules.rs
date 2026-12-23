//! The Rust rules a standing member's conversation reads once. `co staff card --hook` marks the conversation
//! due when it starts and after each compaction; its first tool call on a `.rs` file takes the mark, and `co hook post`
//! adds the rust-code-quality skill to that call's result. The owner's and the manager's sessions are never marked.

use std::ffi::OsStr;
use std::fmt;
use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use co_core::Home;
use co_core::company::OWNER;
use co_messages::envelope::MessageId;
use rustix::fs::{Mode, OFlags};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::cmd::hook::post::Conversation;

/// What heads the rules in the tool result.
pub struct Heading;

impl fmt::Display for Heading {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{OWNER}'s Rust rules, which every change and review of Rust in this conversation follows: \
             `~/.claude/skills/rust-code-quality/SKILL.md`, loaded here at the first tool call on a `.rs` file, so it \
             needs no read of its own:"
        )
    }
}

/// The marks of the conversations due the rules, and the skill that holds them.
pub struct Rules {
    /// The folder of marks, one empty file per conversation.
    due: PathBuf,
    /// The skill.
    skill: PathBuf,
}

/// Why a conversation was not marked, or its mark or the skill did not read.
#[derive(Debug, Error)]
pub enum RulesError {
    /// The session names a conversation no file may be named by.
    #[error("the session's conversation {0:?} names no file")]
    Named(String),
    /// A file did not read or write.
    #[error("{path}: {error}")]
    Io {
        /// The file.
        path: PathBuf,
        /// What failed.
        error: io::Error,
    },
}

/// The tool call in Claude Code's PostToolUse input: the tool, what it was given and what it answered, the fields
/// that name the files it touched.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    /// The tool.
    pub tool_name: String,
    /// What the tool was given.
    #[serde(default)]
    pub tool_input: ToolInput,
    /// What the tool answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_response: Option<ToolResponse>,
    /// What the conversation reads of a call that failed, which has no answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A tool's input, the fields that name a file or hold what goes into one: each absent for a tool that takes none.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolInput {
    /// Read, Edit, Write and MultiEdit's file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
    /// The text Write puts into its file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// The text Edit puts in place of another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_string: Option<String>,
    /// Grep and Glob's folder or file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Grep's file filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glob: Option<String>,
    /// Glob's pattern, or Grep's regex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// Grep's file type.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Bash's command line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The Skill tool's skill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    /// Whether Bash's command runs beside the turn.
    #[serde(default)]
    pub run_in_background: bool,
}

impl ToolInput {
    /// Whether Bash's command line marks messages read: `co msg inbox`, for each one it prints, or `co msg read`.
    pub fn marks_read(&self) -> bool {
        let marks = |line: &str| line.contains("msg inbox") || line.contains("msg read");
        self.command.as_deref().is_some_and(marks)
    }

    /// The words of Bash's command line, split at blanks, quotes and shell operators.
    fn words(&self) -> impl Iterator<Item = &str> {
        self.command
            .as_deref()
            .into_iter()
            .flat_map(|line| line.split(|c: char| c.is_whitespace() || ";|&()<>'\"`".contains(c)))
    }
}

/// A tool's answer: Bash's output, each field absent for any other tool.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolResponse {
    /// What the command printed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdout: Option<String>,
    /// What a Write did: `create` for a file that was not there, `update` for another.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// What it printed on standard error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stderr: Option<String>,
    /// The file that holds the output, when it is too long for the conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persisted_output_path: Option<String>,
}

/// The message whose header `line` is, as `co msg` prints one: `<id> from <sender> to <members> at <time>`.
fn message_id(line: &str) -> Option<MessageId> {
    let (id, rest) = line.split_once(" from ")?;
    let id = id.parse().ok()?;
    (rest.contains(" to ") && rest.contains(" at ")).then_some(id)
}

/// The tools that write a file whole or in part.
const WRITES: [&str; 3] = ["Write", "Edit", "MultiEdit"];

/// How a transcript's result of a Write opens when the file was not there before.
const CREATED: &str = "File created successfully at";

impl ToolCall {
    /// The line that names each message in the file the call's output went to, when the call marked messages read:
    /// nothing brings them again, and the conversation holds the file's first lines alone. A file that does not read
    /// is named without them.
    pub fn messages_in_file(&self) -> Option<String> {
        let file = self.tool_response.as_ref()?.persisted_output_path.as_deref()?;
        if !self.tool_input.marks_read() {
            return None;
        }
        let ids = match fs::read(file) {
            Ok(output) => {
                let output = String::from_utf8_lossy(&output);
                let ids: Vec<String> = output.lines().filter_map(message_id).map(|id| id.to_string()).collect();
                if ids.is_empty() {
                    return None;
                }
                format!("messages {}", ids.join(", "))
            }
            Err(error) => {
                tracing::warn!(%file, %error, "co hook post: a long output's file did not read");
                "the messages this call printed".to_owned()
            }
        };
        Some(format!(
            "The file {file} holds {ids}, which count as read now, so nothing brings them again. Read them there before \
             your next step."
        ))
    }

    /// The file the call wrote: a Write's, Edit's or MultiEdit's; none for any other tool.
    pub fn written(&self) -> Option<&Path> {
        let path = self.tool_input.file_path.as_deref()?;
        WRITES.contains(&self.tool_name.as_str()).then(|| Path::new(path))
    }

    /// The file the call wrote that was not there before, as its result says: in a hook by its type, in a transcript by
    /// its text.
    pub fn created(&self) -> Option<&Path> {
        let response = self.tool_response.as_ref()?;
        let told = response.stdout.as_deref().is_some_and(|text| text.starts_with(CREATED));
        self.written()
            .filter(|_| told || response.kind.as_deref() == Some("create"))
    }

    /// Whether the call touched Rust: it names a `.rs` file or Grep's `rust` type, its command line names a `.rs`
    /// path or runs cargo, or it printed a diff of a `.rs` file (`co pr diff`, `git diff`).
    pub fn touches_rust(&self) -> bool {
        let given = &self.tool_input;
        let named = [&given.file_path, &given.path, &given.glob]
            .into_iter()
            .flatten()
            .any(|path| path.ends_with(".rs"));
        let globbed = self.tool_name == "Glob" && given.pattern.as_deref().is_some_and(|glob| glob.ends_with(".rs"));
        let ran = given.words().any(|word| word.ends_with(".rs") || word == "cargo");
        named || globbed || ran || given.kind.as_deref() == Some("rust") || self.diffs_rust()
    }

    /// Whether the call reads the skill `file`: a Read of it, a command naming it, or the Skill tool loading its
    /// folder. Paths compare by their last two parts, the folder and the file, as `~`, `$HOME` and an absolute path
    /// all name it.
    pub fn reads_skill(&self, file: &Path) -> bool {
        let tail = |path: &Path| {
            let parts = path.components().rev().take(2);
            parts.map(|part| part.as_os_str().to_owned()).collect::<Vec<_>>()
        };
        let wanted = tail(file);
        let named = |path: &str| tail(Path::new(path)) == wanted;
        let folder = file.parent().and_then(Path::file_name).and_then(OsStr::to_str);
        let given = &self.tool_input;
        let loaded = self.tool_name == "Skill" && given.skill.as_deref().is_some_and(|skill| Some(skill) == folder);
        given.file_path.as_deref().is_some_and(named) || given.words().any(named) || loaded
    }

    /// Whether the call printed a diff that touches a `.rs` file.
    fn diffs_rust(&self) -> bool {
        let printed = self
            .tool_response
            .as_ref()
            .and_then(|response| response.stdout.as_deref());
        printed.is_some_and(|stdout| {
            stdout.lines().any(|line| {
                let header = ["+++ ", "--- ", "diff --git "]
                    .iter()
                    .any(|head| line.starts_with(head));
                header && line.trim_end().ends_with(".rs")
            })
        })
    }
}

impl Rules {
    /// The marks and skill under `home`.
    pub fn of(home: &Home) -> Rules {
        Rules {
            due: home.rules_due(),
            skill: home.rust_rules(),
        }
    }

    /// Marks the conversation `claude` due: an empty `0600` file in a `0700` folder, created never through a link. A
    /// home without the skill has no rules, so it marks none.
    pub fn due(&self, claude: &str) -> Result<(), RulesError> {
        let conversation: Conversation = claude.parse().map_err(|_| RulesError::Named(claude.to_owned()))?;
        if matches!(self.skill.try_exists(), Ok(false)) {
            return Ok(());
        }
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.due)
            .map_err(|error| RulesError::Io {
                path: self.due.clone(),
                error,
            })?;
        let mark = self.mark(&conversation);
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        rustix::fs::open(&mark, flags, Mode::from_raw_mode(0o600))
            .map(drop)
            .map_err(|errno| RulesError::Io {
                path: mark,
                error: errno.into(),
            })
    }

    /// Whether `conversation` is due the rules. A mark that does not read is none, logged with its path.
    pub fn is_due(&self, conversation: &Conversation) -> bool {
        let mark = self.mark(conversation);
        match fs::symlink_metadata(&mark) {
            Ok(_) => true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => {
                let error = RulesError::Io { path: mark, error };
                tracing::warn!(%error, "co hook post: the Rust rules' mark did not read");
                false
            }
        }
    }

    /// The rules to add to the result of `call`, taken once: none unless `conversation` is due and the call touched
    /// Rust. A call that reads the skill itself takes the mark and adds nothing, so the conversation holds one copy. A
    /// skill that does not read adds nothing and leaves the mark for a later call, logged with its path; of two calls
    /// at once, the one that takes the mark adds the rules.
    pub fn take(&self, conversation: &Conversation, call: &ToolCall) -> Option<String> {
        if call.reads_skill(&self.skill) {
            self.took(conversation);
            return None;
        }
        if !call.touches_rust() {
            return None;
        }
        let skill = match fs::read_to_string(&self.skill) {
            Ok(text) => Skill(text),
            Err(error) => {
                let error = RulesError::Io {
                    path: self.skill.clone(),
                    error,
                };
                tracing::warn!(%error, "co hook post: the Rust rules did not read");
                return None;
            }
        };
        self.took(conversation)
            .then(|| format!("{Heading}\n\n{}", skill.body()))
    }

    /// Whether this call took `conversation`'s mark: false when another took it first, or, logged, when it did not
    /// go.
    fn took(&self, conversation: &Conversation) -> bool {
        let mark = self.mark(conversation);
        match fs::remove_file(&mark) {
            Ok(()) => true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => {
                let error = RulesError::Io { path: mark, error };
                tracing::warn!(%error, "co hook post: the Rust rules' mark did not go");
                false
            }
        }
    }

    /// The mark of `conversation`.
    fn mark(&self, conversation: &Conversation) -> PathBuf {
        self.due.join(conversation.as_str())
    }
}

/// A skill file's text.
pub(crate) struct Skill(pub(crate) String);

impl Skill {
    /// The text past its frontmatter, the `---` block that names and describes the skill for a listing.
    pub(crate) fn body(&self) -> &str {
        self.0
            .strip_prefix("---\n")
            .and_then(|rest| rest.split_once("\n---\n"))
            .map_or(self.0.as_str(), |(_, body)| body)
            .trim_start()
    }
}
