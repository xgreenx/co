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
use co_review::own_piece::ActOn;

use super::push_stop::Words;
use crate::{
    Company,
    cmd::company::Taking,
};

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

    /// Refuses `call`, run in `cwd` by `git`, as a push of another piece than this chat works on. One that can't be placed goes on.
    pub(crate) fn pushes_strange(
        &self,
        git: GitShim<'_>,
        (call, cwd): (&GitCall, &Path),
    ) -> Result<(), Refusal> {
        let branches = self.branches_sent(git, (call, cwd)).unwrap_or_else(|error| {
            tracing::debug!(%error, "which branches a push sends is not known, so it goes");
            Vec::new()
        });
        match branches.is_empty() {
            true => Ok(()),
            false => self.in_its_chat(&ActOn {
                branches,
                ..ActOn::work()
            }),
        }
    }

    /// The branches that `call`, run in `cwd` by `git`, sends as its own work, each with its repository. None for what names no
    /// branch, and for the push of a join, which goes to the request of others.
    fn branches_sent(
        &self,
        git: GitShim<'_>,
        (call, cwd): (&GitCall, &Path),
    ) -> Result<Vec<(Repo, String)>, Refusal> {
        let is_dry = PushWords::of(call).is_some_and(|push| push.is_dry());
        let Words::Push(push) = Words::of(call, cwd) else {
            return Ok(Vec::new());
        };
        if is_dry || Taking::told(self.env())?.is_some() {
            return Ok(Vec::new());
        }
        let mut names = push.names(self)?;
        names.retain(|name| !name.is_empty());
        let (repos, _) = git.push_repos(call, push.remote.as_deref())?;
        let branches = repos.iter().flat_map(|repo| {
            let names = names.iter();
            names.map(|name| (repo.clone(), name.clone()))
        });
        Ok(branches.collect())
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
        let (repos, known) = git.push_repos(call, remote.as_deref())?;
        if !known {
            return Err(Refusal::new("its remote is no GitHub repository co knows"));
        }
        if !repos.contains(&pr.repo) {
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
