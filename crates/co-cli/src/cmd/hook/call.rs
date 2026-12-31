//! A tool call as Claude Code's hook input holds it: the tool, what it was given and what it answered, and what the
//! call read, wrote and printed.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Lenient,
    RunRef,
};
use co_messages::envelope::MessageId;
use co_session::shown::ShownCall;
use serde::{
    Deserialize,
    Serialize,
};

use crate::cmd::hook::values::Valued;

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
    /// The folder a command of the app's terminal runs in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<PathBuf>,
    /// The Skill tool's skill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    /// Whether Bash's command runs beside the turn.
    #[serde(default)]
    pub run_in_background: bool,
}

impl ToolInput {
    /// The words of `line`, split at blanks, quotes and shell operators.
    pub(crate) fn split(line: &str) -> impl Iterator<Item = &str> {
        line.split(|c: char| c.is_whitespace() || ";|&()<>'\"`".contains(c))
    }

    /// The words of Bash's command line.
    fn words(&self) -> impl Iterator<Item = &str> {
        self.command.iter().flat_map(|line| ToolInput::split(line))
    }

    /// Bash's command line before the first text that it hands a command with `<<`.
    fn before_text(&self) -> Option<&str> {
        self.command.as_deref()?.split("<<").next()
    }

    /// The command line before that text, with the values that it gives its names.
    pub(crate) fn valued(&self) -> Valued {
        Valued::of(self.before_text().unwrap_or_default())
    }

    /// The words of the command line before the first text that it hands a command with `<<`.
    pub(crate) fn typed(&self) -> impl Iterator<Item = &str> {
        self.before_text().into_iter().flat_map(ToolInput::split)
    }

    /// Those of [`ToolInput::typed`] that a command is given: all but the program that starts each one.
    pub(crate) fn arguments(&self) -> impl Iterator<Item = &str> {
        self.commands().flat_map(|words| words.skip(1))
    }

    /// The program that starts each command of [`ToolInput::typed`].
    pub(crate) fn programs(&self) -> impl Iterator<Item = &str> {
        self.commands().filter_map(|mut words| words.next())
    }

    /// The words of each command of [`ToolInput::typed`].
    fn commands(&self) -> impl Iterator<Item = impl Iterator<Item = &str>> {
        let commands = self
            .before_text()
            .into_iter()
            .flat_map(|line| line.split([';', '|', '&', '(', '`', '\n']));
        commands.map(|command| ToolInput::split(command).filter(|word| !word.is_empty()))
    }
}

/// A tool's answer, the fields that `co` reads: each absent for a tool that gives none.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolResponse {
    /// What the command printed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdout: Option<String>,
    /// The lines that Grep found, or the text that a Write wrote. Other tools give another thing this name.
    #[serde(
        default,
        deserialize_with = "Lenient::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub content: Option<String>,
    /// What a Write did: `create` for a file that was not there, `update` for another.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// What it printed on standard error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stderr: Option<String>,
    /// The file that holds the output, when it is too long for the conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persisted_output_path: Option<String>,
    /// What Read read.
    #[serde(
        default,
        deserialize_with = "Lenient::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub file: Option<ReadText>,
    /// The id of the command where it went to the background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_task_id: Option<String>,
    /// The id of what a Monitor runs. Other tools give another thing this name.
    #[serde(
        default,
        deserialize_with = "Lenient::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub task_id: Option<String>,
}

/// The text that Read answers with.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadText {
    /// The lines that it read, without their numbers.
    pub content: String,
}

/// The tools that write a file whole or in part.
const WRITES: [&str; 3] = ["Write", "Edit", "MultiEdit"];

/// How a transcript's result of a Write opens when the file was not there before.
const CREATED: &str = "File created successfully at";

impl From<&ShownCall> for ToolCall {
    fn from(shown: &ShownCall) -> ToolCall {
        ToolCall {
            tool_name: "Bash".to_owned(),
            tool_input: ToolInput {
                command: Some(shown.command.clone()),
                ..ToolInput::default()
            },
            tool_response: Some(ToolResponse {
                stdout: Some(shown.printed.clone()),
                ..ToolResponse::default()
            }),
            error: None,
        }
    }
}

impl ToolCall {
    /// Whether the command line speaks of a workflow.
    pub fn names_workflow(&self) -> bool {
        self.tool_input.words().any(|word| word == "workflow")
    }

    /// The workflow runs whose links the call printed.
    pub fn runs(&self) -> BTreeSet<RunRef> {
        let printed = self
            .tool_response
            .as_ref()
            .and_then(|answer| answer.stdout.as_deref());
        printed
            .into_iter()
            .flat_map(str::split_whitespace)
            .filter_map(|word| word.parse().ok())
            .collect()
    }

    /// What it printed, from the file where the output went to one, or what the conversation reads of its failure; none
    /// where that file does not read.
    pub fn printed(&self) -> Option<String> {
        let answer = self.tool_response.as_ref();
        if let Some(file) =
            answer.and_then(|answer| answer.persisted_output_path.as_deref())
        {
            let output = fs::read(file).inspect_err(|error| {
                tracing::warn!(%file, %error, "co hook: a long output's file did not read");
            });
            return Some(String::from_utf8_lossy(&output.ok()?).into_owned());
        }
        let parts = [
            answer.and_then(|answer| answer.stdout.as_deref()),
            answer.and_then(|answer| answer.stderr.as_deref()),
            self.error.as_deref(),
        ];
        Some(parts.into_iter().flatten().collect::<Vec<_>>().join("\n"))
    }

    /// The line that names each of `read`, the messages that `co msg` marked read in this call, where its output went to a
    /// file: nothing brings them again, and the conversation holds the file's first lines alone.
    pub fn messages_in_file(&self, read: &[MessageId]) -> Option<String> {
        let file = self
            .tool_response
            .as_ref()?
            .persisted_output_path
            .as_deref()?;
        if read.is_empty() {
            return None;
        }
        let ids: Vec<String> = read.iter().map(MessageId::to_string).collect();
        let ids = ids.join(", ");
        Some(format!(
            "The file {file} holds messages {ids}, which count as read now, so nothing brings them again. Read them there before \
             your next step."
        ))
    }

    /// The file the call wrote: a Write's, Edit's or MultiEdit's; none for any other tool.
    pub fn written(&self) -> Option<&Path> {
        let path = self.tool_input.file_path.as_deref()?;
        WRITES
            .contains(&self.tool_name.as_str())
            .then(|| Path::new(path))
    }

    /// The file the call wrote that was not there before, as its result says: in a hook by its type, in a transcript by
    /// its text.
    pub fn created(&self) -> Option<&Path> {
        let response = self.tool_response.as_ref()?;
        let told = response
            .stdout
            .as_deref()
            .is_some_and(|text| text.starts_with(CREATED));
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
        let globbed = self.tool_name == "Glob"
            && given
                .pattern
                .as_deref()
                .is_some_and(|glob| glob.ends_with(".rs"));
        let ran = given
            .words()
            .any(|word| word.ends_with(".rs") || word == "cargo");
        named
            || globbed
            || ran
            || given.kind.as_deref() == Some("rust")
            || self.diffs_rust()
    }

    /// A search in Rust, as a call that touches it and names no file.
    pub(crate) fn seeks_rust() -> ToolCall {
        ToolCall {
            tool_name: "Grep".to_owned(),
            tool_input: ToolInput {
                kind: Some("rust".to_owned()),
                ..ToolInput::default()
            },
            ..ToolCall::default()
        }
    }

    /// Whether the call showed the conversation the skill `file`: a Read of it, a `cat` whose
    /// output goes nowhere else, or the Skill tool loading its folder. Paths compare by their last two parts, the folder and the file,
    /// as `~`, `$HOME` and an absolute path all name it.
    pub fn reads_skill(&self, file: &Path) -> bool {
        let tail = |path: &Path| {
            let parts = path.components().rev().take(2);
            parts
                .map(|part| part.as_os_str().to_owned())
                .collect::<Vec<_>>()
        };
        let wanted = tail(file);
        let named = |path: &str| tail(Path::new(path)) == wanted;
        let given = &self.tool_input;
        match self.tool_name.as_str() {
            "Read" => given.file_path.as_deref().is_some_and(named),
            "Skill" => {
                let folder = file
                    .parent()
                    .and_then(Path::file_name)
                    .and_then(OsStr::to_str);
                given
                    .skill
                    .as_deref()
                    .is_some_and(|skill| Some(skill) == folder)
            }
            _ if self.went_to_a_file() => false,
            _ => {
                // What goes to standard error, or runs only where the command before it failed, sends no output of `cat` away.
                let line = given.command.as_deref().unwrap_or_default();
                let line = line.replace("2>&1", " ").replace("2>", " ");
                let line = line.replace("||", ";").replace("&&", ";");
                line.split([';', '\n']).any(|part| {
                    !part.contains(['|', '>'])
                        && ToolInput::split(part).any(|word| word == "cat")
                        && ToolInput::split(part).any(named)
                })
            }
        }
    }

    /// The same call, with the value of each name that its command line gives one in the name's place.
    pub(crate) fn with_values(&self) -> ToolCall {
        let mut call = self.clone();
        if let Some(line) = &mut call.tool_input.command {
            let before = line.find("<<").unwrap_or(line.len());
            line.replace_range(..before, &self.tool_input.valued().line);
        }
        call
    }

    /// The same call, of which the conversation reads `printed` as its output.
    pub(crate) fn reading(&self, printed: String) -> ToolCall {
        let mut call = self.clone();
        let answer = call.tool_response.get_or_insert_default();
        answer.stdout = Some(printed);
        answer.persisted_output_path = None;
        call
    }

    /// Whether the output was too long for the conversation, which holds its start alone or its two ends.
    pub fn went_to_a_file(&self) -> bool {
        let response = self.tool_response.as_ref();
        response.is_some_and(|response| response.persisted_output_path.is_some())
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
