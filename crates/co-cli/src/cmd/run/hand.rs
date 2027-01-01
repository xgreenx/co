//! `co run hand`: a script that `by_hand` of `lanes.toml` names, started here with the real programs past the stand-ins
//! of `bin/builds`, since it writes what it builds into the clone, where a run's files don't arrive.

use std::{
    path::Path,
    process::{
        self,
        ExitCode,
    },
};

use clap::Args;
use co_core::Refusal;
use co_run::Lanes;

use super::start::HereAndNow as _;
use crate::{
    Company,
    cmd::hook::shelltoml::ShellToml,
};

/// `co run hand`.
#[derive(Debug, Args)]
pub struct HandArgs {
    /// The script and its words, read by no shell.
    #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
    command: Vec<String>,
}

impl HandArgs {
    /// Starts the script where `by_hand` names its file, and ends with its own exit code; refuses any other.
    pub(crate) fn run(self, company: &Company<'_>) -> Result<ExitCode, Refusal> {
        let Some((script, words)) = self.command.split_first() else {
            return Err(Refusal::new("co run hand: name the script"));
        };
        let name = Path::new(script)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(script);
        if !Lanes::of(company.build())?.free(&[name.to_owned()]) {
            return Err(Refusal::new(format!(
                "`{name}` is not named by `by_hand` of lanes.toml: `co run hand` starts only those; a build or a test \
                 goes in with `co run add`"
            )));
        }
        Ok(process::Command::new(script)
            .args(words)
            .here_and_now(name, &ShellToml::folders(company.build())))
    }
}
