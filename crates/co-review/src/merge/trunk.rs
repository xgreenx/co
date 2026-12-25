//! Whether the main branch a request goes into is red, which stops its merge where a `[[main]]` row of `runs.toml` says
//! so: a merge on top starts the branch's checks anew, and a mend below it never shows that it passed.

use co_core::{MainRow, Message, Refusal, RoleKey};
use co_github::GitHub;
use co_store::store::Store;
use co_store::task::Tasks as _;

use crate::by_itself::Leaves;
use crate::company::{Company, CompanyError};
use crate::merge::MergeRequest;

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
    pub(crate) fn lets(&self, github: &impl GitHub, request: &MergeRequest) -> Result<Option<String>, Refusal> {
        let pr = &request.pr;
        let stopping = self.mains.iter().filter(|row| row.stops_merges && row.repo == pr.repo);
        let rows: Vec<MainRow> = stopping.cloned().collect();
        if rows.is_empty() {
            return Ok(None);
        }
        let found = match Leaves::red(github, &pr.repo, &rows, |_| false) {
            Ok(found) => found,
            Err(why) => {
                return Ok(Some(format!(
                    "whether {}'s main branch is red is not known: {why}",
                    pr.repo
                )));
            }
        };
        let Some(red) = found.iter().find(|found| matches!(found, Leaves::Red { .. })) else {
            let passed = || format!("the newest run that tells on {}'s main branch passed", pr.repo);
            return Ok(found
                .first()
                .map(Leaves::to_string)
                .or_else(|| self.mends.map(|_| passed())));
        };
        match self.mends {
            Some(what) => Ok(Some(format!("{red}; {pr} mends it: {what}"))),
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
            Err(why) => format!("{told}\nIts thread can't be written: {}", Refusal::from(why).reason()),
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
        store.write(|write| self.append(write, &task.id, said.into(), Some(told)))?;
        Ok(())
    }
}
