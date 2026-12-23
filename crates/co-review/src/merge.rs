//! `co pr merge`: a PR merged at the head its merger names, once what a merge can miss is read: an open point of a
//! person, a failed check, a hold, a head that moved.

use std::fmt::{self, Display, Formatter};
use std::thread;
use std::time::Duration;

use co_core::company::OWNER;
use co_core::{AskedMethod, Decision, GateName, MANAGER, MergedBy, PrState, PullRequestRef, Refusal, Sha};
use co_github::{FileDiff, GitHub, GitHubReview, MergeMethod, MergeStatus, Merger, Note, RollupState};
use co_ledger::needs::Blocked;
use co_store::task::Tasks;

use crate::company::{Company, CompanyError};
use crate::state::{LastVerdict, Quoted, Standing, State};

/// One merge `co pr merge` is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeRequest {
    /// The PR.
    pub pr: PullRequestRef,
    /// The head to merge.
    pub sha: Sha,
    /// Whether it is a joint request, which merges by a merge commit whatever the repo's method: the heads it joins
    /// then count as merged.
    pub joint: bool,
    /// Whether its merger read the points and the checks a call without it stopped on.
    pub read: bool,
}

/// How often, and how far apart, GitHub is asked again whether a PR merges while it works that out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AskAgain {
    /// The most asks after the first.
    pub times: u32,
    /// The wait before each.
    pub apart: Duration,
}

impl Default for AskAgain {
    /// Fifteen seconds in all.
    fn default() -> AskAgain {
        AskAgain {
            times: 5,
            apart: Duration::from_secs(3),
        }
    }
}

impl AskAgain {
    /// Waits until `github` knows of each of `prs` whether it merges, or the last ask is spent.
    #[expect(
        clippy::disallowed_methods,
        reason = "GitHub announces nowhere that it worked out whether a PR merges"
    )]
    fn settle(self, github: &impl GitHub, prs: &[PullRequestRef]) {
        for _ in 0..self.times {
            thread::sleep(self.apart);
            let settled = github
                .merge_states(prs)
                .is_ok_and(|states| states.values().all(|merge| merge.status != MergeStatus::Unknown));
            if settled {
                return;
            }
        }
    }
}

/// A request with where its PR stood and whether it may merge.
struct Looked<'r> {
    request: &'r MergeRequest,
    state: Option<State>,
    mergeable: Result<Mergeable<'r>, CompanyError>,
}

/// A PR `co pr merge` may merge, every check passed.
#[derive(Clone, Debug)]
pub struct Mergeable<'a> {
    request: &'a MergeRequest,
    method: MergeMethod,
}

impl Mergeable<'_> {
    /// How it merges.
    pub fn method(&self) -> MergeMethod {
        self.method
    }

    /// Merges it on `github`.
    pub fn merge(self, github: &impl Merger) -> Result<(), Refusal> {
        let MergeRequest { pr, sha, .. } = self.request;
        github.merge(pr, sha, self.method).map_err(|e| {
            Refusal::new(format!(
                "{e}\nWhether it merged is not known: `co pr state {pr}` tells."
            ))
        })
    }
}

/// What became of one request.
#[derive(Debug)]
pub struct Attempt<'a> {
    /// The request.
    pub request: &'a MergeRequest,
    /// Where its PR stood before any request merged; none when it did not read.
    pub state: Option<State>,
    /// How it merged, or why it did not.
    pub merged: Result<MergeMethod, Refusal>,
}

/// The files a change to which the owner may have to allow first.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Guarded {
    /// Who reviews: every change waits for the owner's yes.
    Reviewers,
    /// What the repo's CI runs: one that affects production does.
    Ci,
}

impl Guarded {
    /// What `path` is of; none for every other file.
    fn of(path: &str) -> Option<Guarded> {
        match path.rsplit('/').next() {
            Some("CODEOWNERS") => Some(Guarded::Reviewers),
            _ => path.starts_with(".github/").then_some(Guarded::Ci),
        }
    }

    /// Why a PR's `files`, by their new and old paths, stop its merge until read: a line for each kind it changes.
    fn stops(files: &[FileDiff]) -> impl Iterator<Item = String> {
        [Guarded::Reviewers, Guarded::Ci].into_iter().filter_map(|kind| {
            let paths: Vec<&str> = files
                .iter()
                .flat_map(FileDiff::paths)
                .filter(|path| Guarded::of(path) == Some(kind))
                .collect();
            (!paths.is_empty()).then(|| format!("{kind}: {}", paths.join(", ")))
        })
    }
}

impl Display for Guarded {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "it waits for {OWNER}'s yes")?;
        match self {
            Guarded::Reviewers => Ok(()),
            Guarded::Ci => {
                f.write_str(" if it affects production: deploys, releases, production credentials or environments")
            }
        }
    }
}

impl State {
    /// The points of the repo's people a merger answers or reads first: each newer than the last approval, and every
    /// one where no reviewer approved.
    fn open_points(&self) -> Vec<&Note> {
        let approvals = self.reviews.iter().flat_map(|(_, verdicts)| verdicts);
        let approved = approvals
            .filter(|verdict| verdict.decision == Decision::Approve)
            .map(|verdict| verdict.at)
            .max();
        let notes = self.standing.activity.notes.iter();
        notes
            .filter(|note| note.asks() && approved.is_none_or(|approved| note.at > approved))
            .collect()
    }

    /// The reviewers whose last verdict asks for changes, each with the head it judged.
    fn objections(&self) -> Option<String> {
        let last = self.reviews.iter().flat_map(|(_, verdicts)| verdicts);
        let named: Vec<String> = last
            .filter(|verdict| verdict.decision == Decision::Changes)
            .map(|verdict| match verdict.sha == self.standing.ci.head {
                true => format!("{} {} at this head", verdict.role, verdict.by),
                false => format!("{} {} at an older head", verdict.role, verdict.by),
            })
            .collect();
        (!named.is_empty()).then(|| named.join(", "))
    }

    /// Whether the manager holds the merge: their last verdict asks for changes at the PR's head.
    fn held(&self) -> bool {
        let mut last = self.reviews.iter().flat_map(|(_, verdicts)| verdicts);
        last.any(|verdict| {
            verdict.role == MANAGER && verdict.decision == Decision::Changes && verdict.sha == self.standing.ci.head
        })
    }

    /// What the checks still owe: the failed ones by name, those billing kept from starting aside, that they failed
    /// where GitHub names none, or that some run.
    fn owed_checks(&self) -> Option<String> {
        let ci = &self.standing.ci;
        let failed: Vec<&str> = ci
            .failing
            .iter()
            .filter(|name| !ci.refused.contains(name))
            .map(String::as_str)
            .collect();
        match ci.state {
            _ if !failed.is_empty() => Some(format!("failed checks: {}", failed.join(", "))),
            _ if ci.red() => Some("the checks failed, and GitHub names none".to_owned()),
            Some(RollupState::Pending | RollupState::Expected) => Some("checks still running".to_owned()),
            _ => None,
        }
    }
}

impl Company<'_> {
    /// Merges each of `requests` on its own as the answer is iterated, in their order: one refused stops no other. Every
    /// PR is read before the first merges, so no merge leaves GitHub still working out whether the next one does. While
    /// GitHub works it out for one of them it is asked `again`, and after that wait every PR is read anew. What the
    /// company's store holds against one is read again right before it merges.
    pub fn merge<'r>(
        &self,
        github: &(impl GitHub + Merger),
        requests: &'r [MergeRequest],
        again: AskAgain,
    ) -> impl Iterator<Item = Attempt<'r>> {
        let mut looked = self.look(github, requests);
        let unsettled: Vec<PullRequestRef> = looked
            .iter()
            .filter(|looked| matches!(looked.mergeable, Err(CompanyError::Unsettled(_))))
            .map(|looked| looked.request.pr.clone())
            .collect();
        if !unsettled.is_empty() {
            again.settle(github, &unsettled);
            looked = self.look(github, requests);
        }
        looked.into_iter().map(|looked| {
            let Looked {
                request,
                state,
                mergeable,
            } = looked;
            let merged = mergeable.map_err(Refusal::from).and_then(|mergeable| {
                self.unstopped(request)?;
                let method = mergeable.method();
                mergeable.merge(github).map(|()| method)
            });
            Attempt { request, state, merged }
        })
    }

    /// Where the PR of each of `requests` stands now, and whether it may merge.
    fn look<'r>(&self, github: &impl GitHub, requests: &'r [MergeRequest]) -> Vec<Looked<'r>> {
        let look = |request: &'r MergeRequest| match self.state(github, &request.pr) {
            Ok(state) => Looked {
                request,
                mergeable: self.mergeable(github, request, &state),
                state: Some(state),
            },
            Err(unread) => Looked {
                request,
                state: None,
                mergeable: Err(unread),
            },
        };
        requests.iter().map(look).collect()
    }

    /// Refused when the store holds what stops `request` by now, though it held nothing when its PR was read.
    fn unstopped(&self, request: &MergeRequest) -> Result<(), CompanyError> {
        let MergeRequest { pr, sha, read, .. } = request;
        self.may_merge(pr)?;
        let changes = self.reviews(pr)?.into_iter().flat_map(|(_, verdicts)| verdicts);
        let mut stops = changes.filter(|verdict| {
            let held = verdict.role == MANAGER && verdict.sha == sha.as_str();
            verdict.decision == Decision::Changes && (held || !read)
        });
        match stops.next() {
            Some(LastVerdict { role, by, .. }) => Err(Refusal::new(format!(
                "{pr} is not merged: {role} {by} asked for changes while the merges ran."
            ))
            .into()),
            None => Ok(()),
        }
    }

    /// Whether this session may merge `request`'s PR now, from `state` and what `github` tells of its reviews and its
    /// repository. Refused for a session that is no owner of the merge gate, in a repo the owner merges, for a PR held
    /// back, stacked or into a branch that is not the repo's default, at another head than `state`'s, while GitHub
    /// blocks it or a person's changes request or the manager's changes at its head stand; and, until its merger read
    /// them, on open points, a reviewer's standing changes, checks that failed or still run, and files whose change
    /// the owner allows.
    pub fn mergeable<'r>(
        &self,
        github: &impl GitHub,
        request: &'r MergeRequest,
        state: &State,
    ) -> Result<Mergeable<'r>, CompanyError> {
        let MergeRequest { pr, sha, joint, read } = request;
        let repo = &pr.repo;
        self.may_merge(pr)?;
        let refused = |why: String| Err(Refusal::new(why).into());
        let Standing { ci, merge, .. } = &state.standing;
        if merge.state != PrState::Open {
            return refused(format!("{pr} is {}.", merge.state));
        }
        if ci.head != sha.as_str() {
            return refused(format!("{pr} is at {}, not {sha}: read what changed first.", ci.head));
        }
        if ci.draft {
            return refused(format!("{pr} is a draft: its author marks it ready."));
        }
        if let Some(base) = &merge.stacked_on {
            return refused(format!("{pr} merges after {base}, its base."));
        }
        if !merge.into_default {
            return refused(format!(
                "{pr} would merge into {}, not the repo's default branch: retarget it first.",
                ci.base
            ));
        }
        if state.held() {
            return refused(format!("the manager holds {pr}: their changes stand at its head."));
        }
        if merge.status == MergeStatus::Unknown {
            return Err(CompanyError::Unsettled(pr.clone()));
        }
        // An unstable PR merges: its checks are read below.
        if let Some(blocked) = Blocked::of(Some(merge)).filter(|blocked| *blocked != Blocked::CiRed) {
            return refused(format!("{pr} does not merge: {blocked}."));
        }
        let reviews = github.reviews(pr)?;
        let vetoers = GitHubReview::vetoers(&reviews);
        if !vetoers.is_empty() {
            return refused(format!(
                "{} asked for changes on {pr}; each lifts it on GitHub first.",
                vetoers.join(", ")
            ));
        }
        if !read {
            let mut why = Vec::new();
            let points = state.open_points();
            if !points.is_empty() {
                let quoted: String = points.into_iter().map(|note| Quoted(note).to_string()).collect();
                why.push(format!("open points of the repo's people:\n{}", quoted.trim_end()));
            }
            why.extend(
                state
                    .objections()
                    .map(|reviewers| format!("changes asked, with no verdict since: {reviewers}")),
            );
            why.extend(state.owed_checks());
            let files = github.pr_files(pr)?;
            why.extend(Guarded::stops(&files));
            if !why.is_empty() {
                return refused(format!(
                    "{pr} is not merged.\n{}\nRead each, then add --read.",
                    why.join("\n")
                ));
            }
        }
        let methods = github.merge_methods(repo)?;
        let (asked, by) = match joint {
            true => (AskedMethod::Merge, "a joint request"),
            false => (self.config.approvals.merge.method_of(repo), "build/approvals.toml"),
        };
        match methods.choose(asked, merge.rebaseable) {
            Some(method) => Ok(Mergeable { request, method }),
            None => refused(format!("{repo} allows no {asked}; {by} asks for one.")),
        }
    }

    /// Refused unless the company merges in `pr`'s repo, and this session holds a position in the PR's task that owns
    /// the merge gate.
    fn may_merge(&self, pr: &PullRequestRef) -> Result<(), CompanyError> {
        let approvals = &self.config.approvals;
        if approvals.merge.merger_of(&pr.repo) == MergedBy::Owner {
            return Err(Refusal::new(format!("{OWNER} merges in {} (build/approvals.toml).", pr.repo)).into());
        }
        let url = pr.to_string();
        let listing = self.store.tasks()?;
        let Some(task) = listing.task_of(&url) else {
            return Err(Refusal::new(format!("no task links {pr}; its author links it first: co pr link.")).into());
        };
        let owners = approvals.gate(GateName::Merge).map(|gate| gate.owners.as_slice());
        let owners: Vec<&str> = owners.unwrap_or_default().iter().map(String::as_str).collect();
        self.member(task, &owners)?;
        Ok(())
    }
}
