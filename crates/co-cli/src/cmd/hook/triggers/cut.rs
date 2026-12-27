//! A variable that zsh cut, as it read `$VAR:` as a modifier.

use std::sync::LazyLock;

use co_core::pattern;
use regex::Regex;

use crate::cmd::hook::triggers::called::Call;

/// An unbraced variable before a colon that zsh reads as a modifier: the modifier's letter, then the text it stood in.
static MODIFIED: LazyLock<Regex> =
    pattern!(r"\$[A-Za-z_]\w*:([aAcehlpPqQrstuwWx])([\w/.&-]{3,})");
/// A line that says a command failed.
static FAILED: LazyLock<Regex> =
    pattern!(r"fatal: |error: |bad substitution|unrecognized modifier|(?i:no such file)");

impl Call {
    /// Whether an error shows what zsh made of an unbraced `$VAR:`: the text after the modifier's letter without that
    /// letter, or the shell's own words for a modifier it could not read.
    pub(crate) fn shows_a_cut_variable(&self) -> bool {
        let Some(command) = self.tool.tool_input.command.as_deref() else {
            return false;
        };
        let mut cuts = MODIFIED.captures_iter(command).peekable();
        if cuts.peek().is_none() {
            return false;
        }
        let printed = self.printed();
        let errors: Vec<&str> = printed
            .lines()
            .filter(|line| FAILED.is_match(line))
            .collect();
        cuts.any(|cut| {
            let (letter, rest) = (&cut[1], &cut[2]);
            errors.iter().any(|error| {
                let cut_short = error
                    .match_indices(rest)
                    .any(|(at, _)| !error[..at].ends_with(letter));
                let refused = error.contains("bad substitution")
                    || error.contains("unrecognized modifier");
                cut_short || error.starts_with("(eval):") && refused
            })
        })
    }
}
