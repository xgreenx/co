//! A tool call with its output, and what the triggers read of it.

use std::{
    borrow::Cow,
    iter,
    path::{
        Path,
        PathBuf,
    },
};

use crate::cmd::hook::{
    call::ToolCall,
    triggers::{
        event::Event,
        exit::FailedText,
    },
};

/// How a tool result opens in a transcript when its output went to a file.
const PERSISTED: &str = "<persisted-output>";

/// The endings of the files that hold a program.
const PROGRAMS: [&str; 9] = ["py", "sh", "js", "mjs", "ts", "rb", "pl", "rs", "zsh"];

/// A tool call with its output, as `co hook post` reads one, and the search a ToolSearch call names.
pub(crate) struct Call {
    /// The call, its output as its response.
    pub(crate) tool: ToolCall,
    /// The search a ToolSearch call names.
    pub(crate) query: Option<String>,
    /// The folder whose disk it ran on; none in a replay.
    pub(crate) disk: Option<PathBuf>,
}

impl Call {
    /// What it fires triggers with, its result at `delivered`: itself, and each company message its output carries.
    pub(crate) fn events(self, line: usize, delivered: usize) -> Vec<Event> {
        let messages = Event::messages(self.output(), delivered);
        let call = Event::Call {
            line,
            delivered,
            call: Box::new(self),
        };
        iter::once(call).chain(messages).collect()
    }

    /// The command line of a Bash call, as it stands; empty for another tool's.
    pub(crate) fn line(&self) -> &str {
        self.tool.tool_input.command.as_deref().unwrap_or_default()
    }

    /// The path of the file its tool wrote.
    pub(crate) fn wrote(&self) -> Option<Cow<'_, str>> {
        Some(self.tool.written()?.to_string_lossy())
    }

    /// The text that may hold a program: what a tool writes to a program's file, and the command line.
    pub(crate) fn programs(&self) -> impl Iterator<Item = &str> {
        let given = &self.tool.tool_input;
        let programs = self
            .tool
            .written()
            .and_then(Path::extension)
            .is_some_and(|ending| PROGRAMS.iter().any(|program| ending == *program));
        [&given.content, &given.new_string]
            .into_iter()
            .flatten()
            .filter(move |_| programs)
            .map(String::as_str)
            .chain([self.line()])
    }

    /// Whether its output went to a file.
    pub(crate) fn went_to_a_file(&self) -> bool {
        self.tool.went_to_a_file() || self.output().starts_with(PERSISTED)
    }

    /// All it printed: a failed call's error, else its output and its standard error.
    pub(crate) fn printed(&self) -> String {
        let response = self.tool.tool_response.as_ref();
        let parts = [
            self.tool.error.as_deref(),
            response.and_then(|response| response.stdout.as_deref()),
            response.and_then(|response| response.stderr.as_deref()),
        ];
        parts.into_iter().flatten().collect::<Vec<_>>().join("\n")
    }

    /// The tool's name and each path, pattern, skill, search and command line the call names.
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        let given = &self.tool.tool_input;
        let named = [
            &given.file_path,
            &given.path,
            &given.glob,
            &given.pattern,
            &given.skill,
            &self.query,
        ];
        [self.tool.tool_name.as_str()]
            .into_iter()
            .chain(named.into_iter().flatten().map(String::as_str))
            .chain(given.command.as_deref())
    }

    /// The tool's output; a failed call's is its error, without the line that names a command's exit code.
    pub(crate) fn output(&self) -> &str {
        if let Some(error) = self.tool.error.as_deref() {
            return FailedText(error).output();
        }
        let response = self.tool.tool_response.as_ref();
        response
            .and_then(|response| response.stdout.as_deref())
            .unwrap_or_default()
    }
}
