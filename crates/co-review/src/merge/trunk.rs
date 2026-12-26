//! Whether the main branch a request goes into is red, which stops its merge where a `[[main]]` row of `runs.toml` says
//! so: a merge on top starts the branch's checks anew, and a mend below it never shows that it passed.

use co_core::{
    Message,
    PullRequestRef,
    Refusal,
    RoleKey,
};
use co_github::{
    GitHub,
    MainRow,
};
use co_store::{
    store::Store,
    task::Tasks as _,
};

use crate::{
    ahead::Ahead,
    by_itself::Leaves,
    company::{
        Company,
        CompanyError,
    },
    merge::MergeRequest,
};

/// The main branches whose checks are watched, and what the merge asked for mends on a red one.
#[derive(Clone, Copy, Debug, Default)]
pub struct Trunk<'a> {
    /// The `[[main]]` rows.
    pub mains: &'a [MainRow],
    /// What the request mends, in its merger's words.
    pub mends: Option<&'a str>,
}

impl Trunk<'_> {
    /// Refuses `request` while the newest run that says how its main branch stands is red, but for a mend. What there is
    /// to tell beside the merge otherwise: the red run it mends, that nothing there needs a mend, or that GitHub doesn't
    /// say how the branch stands.
    pub(crate) fn lets(
        &self,
        github: &impl GitHub,
        request: &MergeRequest,
    ) -> Result<Option<String>, Refusal> {
        let pr = &request.pr;
        let stopping = self
            .mains
            .iter()
            .filter(|row| row.stops_merges && row.repo == pr.repo);
        let rows: Vec<MainRow> = stopping.cloned().collect();
        if rows.is_empty() {
            return Ok(None);
        }
        let stands =
            match Leaves::red(github, &Ahead::default(), (&pr.repo, &rows), |_| false) {
                Ok(found) => match found
                    .iter()
                    .find(|found| matches!(found, Leaves::Red { .. }))
                {
                    Some(red) => return self.mended(pr, red).map(Some),
                    None => found.first().map(Leaves::to_string),
                },
                Err(why) => Some(format!(
                    "whether {}'s main branch is red is not known: {why}",
                    pr.repo
                )),
            };
        let Some(what) = self.mends else {
            return Ok(stands);
        };
        let stands = stands.unwrap_or_else(|| {
            format!(
                "the newest run that tells on {}'s main branch passed",
                pr.repo
            )
        });
        Ok(Some(format!("{stands}; {pr} was merged to mend: {what}")))
    }

    /// What there is to tell of a merge of `pr` onto a branch that is `red`; refused unless it mends that.
    fn mended(&self, pr: &PullRequestRef, red: &Leaves) -> Result<String, Refusal> {
        match self.mends {
            Some(what) => Ok(format!("{red}; {pr} mends it: {what}")),
            None => Err(Refusal::new(format!(
                "{pr} is not merged: {red}. Wait until a run passes there. If {pr} mends it, merge it with --mends \
                 \"<what is red>\"."
            ))),
        }
    }
}

impl Company<'_, Store> {
    /// `told` of the merge of `request` as a mend, once its thread holds it; with why, where it can't be written.
    pub(crate) fn noted(&mut self, request: &MergeRequest, told: String) -> String {
        match self.notes(request, &told) {
            Ok(()) => told,
            Err(why) => format!(
                "{told}\nIts thread can't be written: {}",
                Refusal::from(why).reason()
            ),
        }
    }

    fn notes(&mut self, request: &MergeRequest, told: &str) -> Result<(), CompanyError> {
        let listing = self.store.as_ref().tasks()?;
        let task = self.linking(&listing, &request.pr)?;
        let said = Message {
            subject: (&request.pr).into(),
            sha: request.sha.clone(),
            role: RoleKey::from(self.member(task, &[])?),
            required: [].into(),
            name: String::new(),
        };
        let store = self.store;
        store.write(|write| {
            self.append(write, &task.id, said.clone().into(), Some(told))
        })?;
        Ok(())
    }
}
