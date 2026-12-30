//! Whether a push comes from the conversation that was begun for the review of the request it changes, asked by `co git`
//! before git runs one. Its author would approve there, as a peer, what they push there. Every other push goes on, and
//! GitHub is asked only in such a conversation.

use std::path::Path;

use co_command::git::GitCall;
use co_core::{
    PullRequestRef,
    Refusal,
};
use co_github::GitHub as _;

use super::push_stop::{
    Push,
    Words,
};
use crate::Company;

impl Company<'_> {
    /// Why `call`, run in `cwd`, is refused as a push to the request whose review this conversation was begun for, of a
    /// member who wrote a part of it; none for any other call. One that can't be placed is refused there too.
    pub(crate) fn pushes_apart(
        &self,
        (call, cwd): (&GitCall, &Path),
    ) -> Result<Option<Refusal>, Refusal> {
        let words = Words::of(call, cwd);
        if words == Words::Other {
            return Ok(None);
        }
        let begun = self
            .looking()
            .and_then(|company| Ok(company.review_apart()?))
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "whether this conversation was begun for a review is not known, so the push goes");
                None
            });
        let Some((pr, _)) = begun else {
            return Ok(None);
        };
        let why = match &words {
            Words::Push(push) => match self.sends_to(push, &pr) {
                Ok(false) => return Ok(None),
                Ok(true) => String::new(),
                Err(error) => {
                    format!(" Whether this push is for it could not be asked: {error}.")
                }
            },
            Words::Unplaced(why) => format!(" This push can be for it: {why}."),
            Words::Other => return Ok(None),
        };
        Ok(Some(Refusal::new(format!(
            "nothing was sent: this conversation was begun for the review of {pr}, and its approve would count for what its \
             author pushes here.{why} Take its row again, `co take <task> <row>`, and push it as the work."
        ))))
    }

    /// Whether `push` sends the branch of `pr`.
    fn sends_to(&self, push: &Push, pr: &PullRequestRef) -> Result<bool, Refusal> {
        let (repos, _) = push.repos(self)?;
        if !repos.contains(&pr.repo) {
            return Ok(false);
        }
        let github = self.github()?;
        for branch in push.names(self)?.iter().filter(|name| !name.is_empty()) {
            if github.open_pr(&pr.repo, branch)?.as_ref() == Some(pr) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
