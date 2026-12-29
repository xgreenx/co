//! Whose the commits of a clone are: ours, or those of a stranger, none of whose code runs by itself.

use std::{
    collections::BTreeSet,
    fmt,
};

use co_core::{
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    ShortSha as _,
};
use co_github::{
    GitHub,
    OpenPull,
};
use co_run::{
    Files,
    Look,
    Stays,
};

/// What tells whose the commits are that a clone has beyond the main branch.
pub struct Whose<'a, G> {
    /// Tells the requests, and which commits it holds.
    pub github: &'a G,
    /// The clone, and its last commit.
    pub files: &'a Files,
    /// What GitHub shows of the repository, where that was asked already.
    pub look: Option<Look>,
    /// Asks for that where it was not, once a commit seems to be a stranger's.
    pub looks: &'a dyn Fn(&Repo) -> Look,
}

/// Why commits count as a stranger's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stranger {
    /// They are in this request, which comes from a stranger's fork.
    Request(PullRequestRef),
    /// GitHub holds this one, and no branch, no request and no log of the clone says whose it is: so stands what somebody
    /// pushed over.
    Nobodys(Sha),
}

impl fmt::Display for Stranger {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Stranger::Request(pr) => write!(f, "{pr} comes from a stranger's fork"),
            Stranger::Nobodys(commit) => write!(
                f,
                "GitHub holds {} in no branch and no request, as it does what a stranger pushed over, so nobody can say whose it \
                 is. If it is yours, `git push -o unchecked=\"<why>\"` to a branch of the repository says so. Else it counts as a \
                 stranger's",
                commit.short_sha()
            ),
        }
    }
}

impl<G: GitHub> Whose<'_, G> {
    /// Why the last commit, or one before it, counts as a stranger's; none where all are ours. One is ours that a branch of the
    /// repository holds, or an open or merged request that is no stranger's, whatever other request lists it too.
    pub fn stranger(&self) -> Result<Option<Stranger>, Refusal> {
        let (Some(repo), Some(commit)) = (&self.files.repo, &self.files.commit) else {
            return Ok(None);
        };
        let clone = &self.files.clone;
        let mut own = self.files.beyond_main(commit)?;
        if own.is_empty() {
            return Ok(None);
        }
        match self
            .look
            .as_ref()
            .map(|look| look.beyond_branches(clone, commit))
        {
            Some(Ok(beyond)) => own = beyond,
            // Nothing says what the branches hold, so each commit is looked for.
            None | Some(Err(_)) => {}
        }
        if own.is_empty() {
            return Ok(None);
        }
        let open = self.github.open_pulls(repo)?;
        let (theirs, ours): (Vec<&OpenPull>, Vec<&OpenPull>) =
            open.iter().partition(|one| one.fork && !one.ours);
        for one in ours.iter().flat_map(|one| &one.commits) {
            own.remove(one);
        }
        let asked = (repo, commit, theirs.as_slice());
        let Some(found) = self.among(asked, &own, self.look.as_ref())? else {
            return Ok(None);
        };
        // The clone may lag behind the branch that holds them, and without the other machine nobody asked for the branches.
        let look = self.look.clone().unwrap_or_else(|| (self.looks)(repo));
        match look.beyond_every_branch(clone, commit) {
            Ok(beyond) => own.retain(|one| beyond.contains(one)),
            Err(error) => {
                tracing::warn!(%error, "co: which branches hold the commits is not known, so they stay a stranger's");
                return Ok(Some(found));
            }
        }
        self.among(asked, &own, Some(&look))
    }

    /// Which of `own`, the last `commit` and those before it, counts as a stranger's: by `theirs`, the open requests of
    /// strangers, and where a `look` came, by the closed ones and by what GitHub holds besides.
    fn among(
        &self,
        (repo, commit, theirs): (&Repo, &Sha, &[&OpenPull]),
        own: &BTreeSet<Sha>,
        look: Option<&Look>,
    ) -> Result<Option<Stranger>, Refusal> {
        let lists = |one: &&&OpenPull| one.commits.iter().any(|sha| own.contains(sha));
        if let Some(one) = theirs.iter().find(lists) {
            return Ok(Some(Stranger::Request(one.pr.clone())));
        }
        let numbers = match look.map(|look| look.requests(own)) {
            Some(Err(why @ Stays::Shut(_))) => return Err(Refusal::of(why)),
            // No stranger has a fork of what GitHub shows to none.
            None | Some(Err(_)) => return Ok(None),
            Some(Ok(numbers)) => numbers,
        };
        let headed: Vec<PullRequestRef> = numbers
            .into_iter()
            .map(|number| PullRequestRef {
                repo: repo.clone(),
                number,
            })
            .collect();
        if !headed.is_empty()
            && let Some(pr) = self.github.stranger_s(&headed)?
        {
            return Ok(Some(Stranger::Request(pr)));
        }
        let left = look
            .map(|look| look.unclaimed(&self.files.clone, commit, own))
            .transpose()?
            .unwrap_or_default();
        if left.is_empty() {
            return Ok(None);
        }
        let held = self.github.carriers(repo, &left)?.into_iter();
        let mut theirs = held.filter(|(_, prs)| !prs.iter().any(|one| one.ours));
        Ok(theirs.next().map(|(commit, prs)| {
            let first = prs.into_iter().next();
            first.map_or(Stranger::Nobodys(commit), |one| Stranger::Request(one.pr))
        }))
    }
}
