//! What the script of another machine says of a run before the queue has it.

use std::path::Path;
use std::time::Duration;

use co_core::{Command, CommandRunner};

use crate::entry::What;
use crate::turn::{NEVER, NOT_NOW};

/// The word before those of a run, by which a script only says whether the run would go.
const ASK: &str = "--ask";

/// How long the script may take, which asks GitHub.
const LONGEST: Duration = Duration::from_secs(60);

/// Where a run would run, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Goes {
    /// On the other machine, or the script gave no answer and the run finds out.
    There,
    /// On this machine, for this reason.
    Here(String),
    /// On neither before whoever adds it mended this.
    Not(String),
}

impl Goes {
    /// What `script` answers about `what`: the run itself on its standard input, the words as it is started with, and
    /// the exit codes of a run that it turns away, each with a line that says why.
    pub fn ask(script: &Path, what: &What, runner: &dyn CommandRunner) -> Goes {
        let (Some(tree), Ok(run)) = (&what.tree, serde_json::to_string(what)) else {
            return Goes::There;
        };
        let words = [
            script.display().to_string(),
            ASK.to_owned(),
            "--tree".to_owned(),
            tree.to_string(),
            what.clone.display().to_string(),
            "--".to_owned(),
        ];
        let command = Command::new(words.into_iter().chain(what.command.iter().cloned()), LONGEST).input(run);
        let done = match runner.run(&command) {
            Ok(done) => done,
            Err(error) => {
                tracing::warn!(%error, "co run: nobody said where the run goes, so it is queued");
                return Goes::There;
            }
        };
        let why = String::from_utf8_lossy(&done.stdout).trim().to_owned();
        match done.code {
            Some(NOT_NOW) if !why.is_empty() => Goes::Here(why),
            Some(NEVER) if !why.is_empty() => Goes::Not(why),
            _ => Goes::There,
        }
    }
}
