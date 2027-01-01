//! A test that macOS alone answers: the manager runs it, and macOS starts no sandbox inside a member's.

use std::fmt;

use co_core::{
    MANAGER,
    Refusal,
    Sha,
    TEAM_LEAD,
};
use co_run::What;
use co_store::called::called;

/// The reason of `lanes.toml` for a test that macOS alone answers.
pub(crate) const MACOS: &str = "macos";

/// The message by which a member asks the manager for such a run, ready to send.
struct Ask<'w> {
    what: &'w What,
    commit: &'w Sha,
    /// What the manager types.
    call: String,
}

impl fmt::Display for Ask<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Ask { what, commit, call } = self;
        write!(
            f,
            "the {} reads the change and runs it outside any sandbox. Say in one line what the change does, and send:\n\
             co msg send {MANAGER} --ask --body-file - <<'ASK'\n\
             Please read this change and run its test, which macOS alone answers.\n\
             - The change: <what it does>\n\
             - Commit {commit} in {}\n\
             - Outside any sandbox, since a run starts in the sandbox of whoever adds it: {call}\n\
             ASK\n\
             Is it a mend that nobody outside may see yet? Then send this to a {} alone.",
            called(MANAGER),
            what.clone.display(),
            called(TEAM_LEAD)
        )
    }
}

/// Why a member asks the manager for a run.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Managers {
    /// A test of it starts a sandbox.
    Sandbox,
    /// Another machine takes what need not run here, and the manager alone runs the rest.
    Macos,
}

impl fmt::Display for Managers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Managers::Sandbox => f.write_str(
                "not queued: a test of it starts a sandbox, which macOS refuses inside a member's",
            ),
            Managers::Macos => write!(
                f,
                "not queued: what cannot run on Linux is the {}'s to run",
                called(MANAGER)
            ),
        }
    }
}

/// A run that the manager does for a member.
pub(crate) trait AskedFor {
    /// Why it is not queued, with the message that asks for it where one may.
    fn asked_for(&self, why: Managers) -> Result<Refusal, Refusal>;
}

impl AskedFor for What {
    fn asked_for(&self, why: Managers) -> Result<Refusal, Refusal> {
        if let Some(server) = &self.server {
            return Ok(Refusal::new(format!(
                "{why}, and it may never run on this machine ({server})"
            )));
        }
        let Some(commit) = self.committed()? else {
            return Ok(Refusal::new(format!(
                "{why}. The {} runs it at a commit: commit your files first, then add it again",
                called(MANAGER)
            )));
        };
        if let Some(no_copy) = self.no_copy()? {
            return Ok(Refusal::new(format!("{why}. But {no_copy}")));
        }
        let folder = self.clone.join(&self.folder);
        let folder = folder.to_string_lossy();
        let mut call = vec!["co", "run", "add"];
        let task = self.task.as_ref().map(ToString::to_string);
        if let Some(task) = &task {
            call.extend(["--task", task]);
        }
        if let Some(row) = &self.row {
            call.extend(["--row", row]);
        }
        call.extend(["--commit", commit.as_str(), "--mac", MACOS, "--"]);
        call.extend(self.command.iter().map(String::as_str));
        let quoted = |words: Vec<&str>| {
            shlex::try_join(words)
                .map_err(|error| Refusal::new(format!("{why}; its words: {error}")))
        };
        let call = format!(
            "{} && {}",
            quoted(vec!["cd", folder.trim_end_matches('/')])?,
            quoted(call)?
        );
        let ask = Ask {
            what: self,
            commit,
            call,
        };
        Ok(Refusal::new(format!("{why}: {ask}")))
    }
}
