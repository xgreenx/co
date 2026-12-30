//! An act goes through from the chat of the piece that it is of: the daemon tells which piece that is, and what keeps the chat
//! from it.

use std::{
    io::{
        self,
        Write as _,
    },
    time::Duration,
};

use co_core::{
    ChangeName,
    GitDir,
    Refusal,
    TaskId,
    daemon::ask,
};
use co_review::own_piece::{
    ActOn,
    GoesOn,
    StrangeRoute,
};

use crate::{
    Company,
    cmd::{
        hook::longrun::KeepsChat,
        msg::{
            ANSWER,
            Desk,
        },
    },
};

impl Company<'_> {
    /// What a member reads who edits a file of `clone` whose `branch` is of another piece than its chat works on. Unknown for a
    /// branch whose piece nobody can tell yet, as one without an open request. An error where the daemon does not say it in
    /// time, one that starts anew among them.
    pub(crate) fn edits_strange(
        &self,
        (clone, branch): (&GitDir, &str),
        within: Duration,
    ) -> Result<GoesOn<String>, Refusal> {
        let Some(repo) = clone.github_origin() else {
            return Ok(GoesOn::Here);
        };
        let on = ActOn {
            branches: vec![(repo, branch.to_owned())],
            ..ActOn::work()
        };
        let desk = Desk::of(self.env(), self.build())?;
        let daemon = desk.daemon()?.restarting_within(Duration::ZERO);
        let whose = ask::<StrangeRoute>(&daemon, &on, within)?;
        Ok(whose.map(|strange| {
            format!(
                "You edit {}, whose branch is {branch}: {strange}",
                clone.checkout().display()
            )
        }))
    }

    /// Refuses the link of `change` to `rows` of a task, which its command found itself where nobody named one, as
    /// [`Company::in_its_chat`] does.
    pub(crate) fn in_chat_of<'r>(
        &self,
        (task, rows): (&TaskId, impl Iterator<Item = &'r str>),
        change: Option<ChangeName>,
    ) -> Result<(), Refusal> {
        let on = ActOn::work().rows(task, rows);
        if on.rows.is_empty() {
            return Ok(());
        }
        self.in_its_chat(&ActOn {
            changes: change.into_iter().collect(),
            ..on
        })
    }

    /// Refuses an act `on` that where it is of another piece than the caller's chat works on. One whose chat can't be moved goes
    /// on, with a line that says why; so does each where the daemon does not tell: this keeps work apart and guards nothing.
    pub(crate) fn in_its_chat(&self, on: &ActOn) -> Result<(), Refusal> {
        let told = self
            .daemon()
            .and_then(|daemon| Ok(ask::<StrangeRoute>(daemon, on, ANSWER)?));
        let strange = told.unwrap_or_else(|error| {
            tracing::debug!(%error, "whether this is of the piece that the chat works on is not known, so it goes on");
            GoesOn::Unknown
        });
        match strange.elsewhere() {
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
