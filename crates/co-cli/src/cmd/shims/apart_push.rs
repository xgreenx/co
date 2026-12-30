//! Whether a push comes from the conversation that was begun for the review of the request it changes, asked by `co git`
//! before git runs one. Its author would approve there, as a peer, what they push there. Every other push goes on; only in
//! such a conversation are git asked what the push would send, and GitHub whose branch that is.

use std::path::Path;

use co_command::git::{
    GitCall,
    GitShim,
    PushWords,
    Sent,
    Would,
};
use co_core::{
    PullRequestRef,
    Refusal,
    Repo,
};
use co_github::GitHub as _;

use crate::Company;

impl Company<'_> {
    /// Why `call`, run in `cwd` by `git`, is refused as a push to the request whose review this conversation was begun for,
    /// of a member who wrote a part of it; none for any other call. One that can't be placed is refused there too.
    pub(crate) fn pushes_apart(
        &self,
        git: GitShim<'_>,
        (call, cwd): (&GitCall, &Path),
    ) -> Result<Option<Refusal>, Refusal> {
        // git refuses one that lacks a value, and would take a word put behind it for that value.
        let Some(push) = PushWords::of(call).filter(|push| !push.lacks_value) else {
            return Ok(None);
        };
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
        let why = match self.sends_to(git, (call, cwd), &push, &pr) {
            Ok(false) => return Ok(None),
            Ok(true) => String::new(),
            Err(error) => {
                format!(" Whether this push is for it could not be asked: {error}.")
            }
        };
        Ok(Some(Refusal::new(format!(
            "nothing was sent: this conversation was begun for the review of {pr}, and its approve would count for what its \
             author pushes here.{why} Take its row again, `co take <task> <row>`, and push it as the work."
        ))))
    }

    /// Whether the push `call`, whose words are `push`, sets the branch of `pr`, by what git says that it would send.
    fn sends_to(
        &self,
        git: GitShim<'_>,
        (call, cwd): (&GitCall, &Path),
        push: &PushWords,
        pr: &PullRequestRef,
    ) -> Result<bool, Refusal> {
        let remote = push.remote.as_ref().map(|remote| remote.to_string_lossy());
        let addresses = self
            .git()?
            .push_addresses(&call.folder(cwd), remote.as_deref())?;
        let mut repos = addresses
            .iter()
            .filter_map(|address| Repo::of_remote(address));
        if !repos.any(|repo| repo == pr.repo) {
            return Ok(false);
        }
        let sent = match git.would(call, push, cwd)? {
            // git names the remote before all that it would do there.
            Would::Send(remote, _) if remote.is_empty() => {
                return Err(Refusal::new("git does not say what it would send"));
            }
            Would::Send(_, sent) => sent,
            Would::Fail(done) => return Err(Refusal::new(done.said())),
        };
        let github = self.github()?;
        for branch in sent.iter().filter_map(Sent::branch) {
            if github.open_pr(&pr.repo, branch)?.as_ref() == Some(pr) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
