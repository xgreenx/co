//! The exit code a command ended with, as a conversation reads it, and the pipe that hides it.

use co_usage::shell::{Ran, Then};
use serde::Deserialize;

use crate::cmd::hook::triggers::called::Call;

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

/// What keeps the exit code of a pipe's first command: the shell's option, and the variable that holds each one.
const KEPT: [&str; 2] = ["pipefail", "pipestatus"];
/// The programs that fail when they find nothing, so at a pipe's end they are the check.
const FINDERS: [&str; 3] = ["grep", "egrep", "rg"];

/// A command whose exit code says whether the next step may run: a program, or a program and what it is asked to do.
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
    /// Whether `ran` is this command.
    pub(crate) fn is(&self, ran: &Ran) -> bool {
        ran.program == self.program && self.verb.as_deref().is_none_or(|verb| ran.verb() == Some(verb))
    }
}

impl Call {
    /// Whether a pipe took the exit code of one of `checked` and `&&` went on after the pipe's last command, which
    /// passes whatever came before it. A finder at the end is itself the check, and a line that sets `pipefail` or
    /// reads `pipestatus` keeps the exit code.
    pub(crate) fn hides_the_exit_of(&self, checked: &[Checked]) -> bool {
        let ran = self.ran();
        let keeps = |arg: &String| KEPT.iter().any(|word| arg.to_ascii_lowercase().contains(word));
        if ran.iter().flat_map(|ran| &ran.args).any(keeps) {
            return false;
        }
        ran.split_inclusive(|ran| ran.then != Then::Pipe).any(|pipeline| {
            pipeline.split_last().is_some_and(|(last, before)| {
                let asks = FINDERS.contains(&last.program.as_str());
                last.then == Then::And && !asks && before.iter().any(|ran| checked.iter().any(|one| one.is(ran)))
            })
        })
    }
}
