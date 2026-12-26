//! Runs without output: one that says nothing for long hangs, and holds its place from all that wait.

use jiff::SignedDuration;
use serde::Deserialize;

use crate::lanes::Program;

/// When a run is ended for its silence.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Silent {
    /// After this long without a word of its output.
    after: SignedDuration,
    /// The programs that work long without a word, such as a proof: none of their runs is ended for it.
    #[serde(default)]
    but: Vec<Program>,
}

impl Silent {
    /// How long a run of `command` may say nothing; none for one that may for as long as it needs.
    pub(crate) fn of(&self, command: &[String]) -> Option<SignedDuration> {
        (!self.but.iter().any(|program| program.starts(command))).then_some(self.after)
    }
}
