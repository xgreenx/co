//! Who works in a repository, and who goes on with a pull request there.

use std::sync::Arc;

use co_core::PullRequestRef;
#[cfg(doc)]
use co_store::roster::Roster;
use co_store::{
    store::ReadStore,
    task::{
        Task,
        Tasks as _,
    },
};

use crate::company::{
    Company,
    CompanyError,
};

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Whether the caller is on an open task that works in `repo`.
    pub fn works_in(&self, repo: &str) -> Result<bool, CompanyError> {
        let listing = self.store.as_ref().tasks()?;
        let named =
            |task: &Task| task.repos.iter().any(|one| one.eq_ignore_ascii_case(repo));
        let mine = |task: &Task| {
            task.open() && task.member_of(&self.session).is_some() && named(task)
        };
        Ok(listing.tasks.iter().any(|task| mine(task)))
    }

    /// The member that goes on with `pr`, by session and name ([`Roster::goes_on`]).
    pub fn author_of(
        &self,
        pr: &PullRequestRef,
    ) -> Result<Option<(String, String)>, CompanyError> {
        let (listing, roster) = (self.store.as_ref().tasks()?, self.staff()?);
        let open = listing
            .tasks
            .iter()
            .map(Arc::as_ref)
            .filter(|task| task.open());
        let author = roster.goes_on(open, pr);
        Ok(author.map(|(member, name)| (member.to_owned(), name.to_owned())))
    }
}
