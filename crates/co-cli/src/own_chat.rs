//! An act goes through from the chat of the piece that it is of: the daemon tells which piece that is, and what keeps the chat
//! from it.

use std::{
    fs,
    io::{
        self,
        Write as _,
    },
    time::Duration,
};

use co_core::{
    GitDir,
    Refusal,
    daemon::ask,
};
use co_review::own_piece::{
    ActOn,
    StrangeRoute,
};

use crate::{
    Company,
    cmd::{
        hook::longrun::KeepsChat,
        msg::ANSWER,
    },
};

impl Company<'_> {
    /// What a member reads who edits a file of `clone` whose branch is of another piece than its chat works on; none else, and
    /// where that is not known.
    pub(crate) fn edits_strange(
        &self,
        clone: &GitDir,
        within: Duration,
    ) -> Option<String> {
        let head = fs::read_to_string(clone.own().join("HEAD")).ok()?;
        let branch = head.trim_end().strip_prefix("ref: refs/heads/")?;
        let on = ActOn {
            branches: vec![(clone.github_origin()?, branch.to_owned())],
            ..ActOn::work()
        };
        let told = self
            .daemon()
            .and_then(|daemon| Ok(ask::<StrangeRoute>(daemon, &on, within)?));
        let told = told.inspect_err(|error| {
            tracing::debug!(%error, "whether an edit is of the piece that the chat works on is not known");
        });
        let strange = told.ok()??;
        Some(format!(
            "You edit {}, whose branch is {branch}: {strange}",
            clone.checkout().display()
        ))
    }

    /// Refuses an act `on` that where it is of another piece than the caller's chat works on. One whose chat can't be moved goes
    /// on, with a line that says why; so does each where the daemon does not tell: this keeps work apart and guards nothing.
    pub(crate) fn in_its_chat(&self, on: &ActOn) -> Result<(), Refusal> {
        let told = self
            .daemon()
            .and_then(|daemon| Ok(ask::<StrangeRoute>(daemon, on, ANSWER)?));
        let strange = told.unwrap_or_else(|error| {
            tracing::debug!(%error, "whether this is of the piece that the chat works on is not known, so it goes on");
            None
        });
        match strange {
            None => Ok(()),
            Some(strange) if strange.stays.is_some() => {
                // Standard error may be closed; the act goes on.
                writeln!(io::stderr(), "co: {strange}").ok();
                Ok(())
            }
            Some(strange) => {
                let keeps = KeepsChat::told_by(self.daemon()?, ANSWER);
                let keeps = keeps.map(|keeps| format!("\n{keeps}")).unwrap_or_default();
                Err(Refusal::new(format!("nothing was done: {strange}{keeps}")))
            }
        }
    }
}
