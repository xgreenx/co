//! The exit code a command ended with, as a conversation reads it.

use serde::Deserialize;

/// How the text of a failed command opens: its exit code, on a line before all it printed.
pub(crate) const EXITED: &str = "Exit code ";

/// What a conversation reads of a call that failed.
pub(crate) struct FailedText<'e>(pub(crate) &'e str);

impl<'e> FailedText<'e> {
    /// The tool's output in it: all but the line that names a command's exit code.
    pub(crate) fn output(&self) -> &'e str {
        match self.0.strip_prefix(EXITED) {
            Some(exited) => exited.split_once('\n').map_or("", |(_, output)| output),
            None => self.0,
        }
    }
}

/// A command: a program, or a program and what it is asked to do.
#[derive(Debug, Deserialize)]
#[serde(from = "String")]
pub struct Checked {
    /// The program's name.
    program: String,
    /// What it is asked to do; none for all of it.
    verb: Option<String>,
}

impl From<String> for Checked {
    fn from(text: String) -> Checked {
        match text.split_once(' ') {
            Some((program, verb)) => Checked {
                program: program.to_owned(),
                verb: Some(verb.to_owned()),
            },
            None => Checked {
                program: text,
                verb: None,
            },
        }
    }
}

impl Checked {
    /// Whether `program`, asked for `verb`, is this command.
    pub(crate) fn is(&self, program: &str, verb: &str) -> bool {
        program == self.program && self.verb.as_deref().is_none_or(|own| own == verb)
    }
}
