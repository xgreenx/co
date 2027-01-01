//! A reviewed release whose runs on GitHub ended: the release operator who approved its commit, and how the runs of its
//! tag ended.

use crate::hook::linked::{
    Linked,
    Present,
};
use co_core::{
    CompanyRoles,
    Decision,
    MANAGER,
    RELEASE_OPERATOR,
    ReleaseRef,
    Sha,
};
use co_github::ActionsRun;
use co_store::index::Index;
use std::{
    collections::BTreeMap,
    fmt,
};

/// The releases a release operator approved at one commit, each with who hears of its runs.
pub(crate) struct Approved(pub(crate) BTreeMap<ReleaseRef, Linked>);

impl Approved {
    /// Those at `sha` in the open tasks of `index`, by the last verdict there of whoever is the release operator of a
    /// company with `roles`: the team lead of its task hears, or the manager who gave it where the company
    /// has no release operator.
    pub(crate) fn at(
        index: &Index,
        sha: &Sha,
        roles: &CompanyRoles,
        present: &Present<'_>,
    ) -> Approved {
        let operator = roles.holder(RELEASE_OPERATOR);
        let mut approved = BTreeMap::new();
        let given = index
            .open()
            .flat_map(|task| task.verdicts().map(move |given| (task, given)));
        let here = given.filter(|(_, given)| {
            given.body.role == operator && given.body.sha.as_ref() == Some(sha)
        });
        for (task, given) in here {
            let Some(release) = given.body.subject.release() else {
                continue;
            };
            approved.remove(release);
            let approves = given.body.decision == Decision::Approve;
            // No worker is written to by name; a manager who does the operator's part is.
            let by = match operator {
                MANAGER => task.member_id(given.session),
                _ => "",
            };
            let linked = approves.then(|| Linked::of(task, by, present)).flatten();
            approved.extend(linked.map(|linked| (release.clone(), linked)));
        }
        Approved(approved)
    }
}

/// A release and the runs its tag started, all ended.
pub(crate) struct Ended<'r> {
    release: &'r ReleaseRef,
    runs: Vec<&'r ActionsRun>,
}

impl<'r> Ended<'r> {
    /// Those of `runs`, a commit's, that `release`'s tag started; none before the first of them, or while one goes on.
    /// A fork's branch may carry the tag's name.
    pub(crate) fn of(
        release: &'r ReleaseRef,
        runs: &'r [ActionsRun],
    ) -> Option<Ended<'r>> {
        let own = |run: &&ActionsRun| {
            run.head_branch == release.tag && run.head_repo == release.repo.as_str()
        };
        let runs: Vec<&ActionsRun> = runs.iter().filter(own).collect();
        let ended = !runs.is_empty() && runs.iter().all(|run| run.completed());
        ended.then_some(Ended { release, runs })
    }
}

impl fmt::Display for Ended<'_> {
    /// The release, then each failed run with its link, or each run when all passed. The link names the run's attempt,
    /// so a run started again is told again.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ReleaseRef { repo, tag } = self.release;
        let failed: Vec<&ActionsRun> = self
            .runs
            .iter()
            .copied()
            .filter(|run| !run.passed())
            .collect();
        let (word, named) = if failed.is_empty() {
            ("built", &self.runs)
        } else {
            ("did not build", &failed)
        };
        let named = named.iter().map(|run| {
            let file = run.path.rsplit('/').next().unwrap_or(&run.path);
            let (state, id, attempt) = (run.state(), run.id, run.attempt);
            format!("{file} {state} https://github.com/{repo}/actions/runs/{id}/attempts/{attempt}")
        });
        write!(
            f,
            "{repo} {tag} {word}: {}",
            named.collect::<Vec<_>>().join("; ")
        )
    }
}
