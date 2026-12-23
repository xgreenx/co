//! `co pr merge`: a PR merged at the head its merger names, once what a merge can miss is read: an open point of a
//! person, a failed check, a hold, a head that moved.

use std::fmt::{self, Display, Formatter};
use std::thread;
use std::time::Duration;

use co_core::company::OWNER;
use co_core::{
    AskedMethod, Changed, Critical, Decision, GateName, MANAGER, PrState, PullRequestRef, Refusal, Ruling, Sha,
};
use co_github::{
    FileDiff, GitHub, GitHubError, GitHubReview, MergeMethod, MergeState, MergeStatus, Merger, Note, RollupState,
};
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

/// What lifts a [`Stop`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopKind {
    /// Something outside the merge has to change first: the PR, its base, GitHub's rules or somebody's word.
    ForGood,
    /// The approval GitHub asks for.
    Approval,
    /// Whoever merges reads it.
    ToRead,
}

/// One thing that keeps a PR from merging.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stop {
    /// What lifts it.
    pub kind: StopKind,
    /// What it is, as `co pr merge` prints it.
    pub why: String,
}

impl Stop {
    fn new(kind: StopKind, why: String) -> Stop {
        Stop { kind, why }
    }

    fn for_good(why: String) -> Stop {
        Stop::new(StopKind::ForGood, why)
    }

    /// The refusal of `pr`'s merge by `stops`: the first one reading does not lift, else all of them to be read.
    /// None without a stop.
    fn refusal(stops: &[Stop], pr: &PullRequestRef) -> Option<Refusal> {
        if let Some(stop) = stops.iter().find(|stop| stop.kind != StopKind::ToRead) {
            return Some(Refusal::new(stop.why.clone()));
        }
        let why: Vec<&str> = stops.iter().map(|stop| stop.why.as_str()).collect();
        (!why.is_empty()).then(|| {
            Refusal::new(format!(
                "{pr} is not merged.\n{}\nRead each, then add --read.",
                why.join("\n")
            ))
        })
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

    /// Whether the last verdict of a reviewer in `role` approves `sha` and carries `check`.
    fn said(&self, sha: &Sha, role: &str, check: &str) -> bool {
        let mut last = self.reviews.iter().flat_map(|(_, verdicts)| verdicts);
        last.any(|verdict| {
            verdict.role == role
                && verdict.decision == Decision::Approve
                && verdict.sha == sha.as_str()
                && verdict.checks.iter().any(|said| said == check)
        })
    }

    /// Whether the manager holds the merge: their last verdict asks for changes at the PR's head.
    fn held(&self) -> bool {
        let mut last = self.reviews.iter().flat_map(|(_, verdicts)| verdicts);
        last.any(|verdict| {
            verdict.role == MANAGER && verdict.decision == Decision::Changes && verdict.sha == self.standing.ci.head
        })
    }

    /// What whoever merges reads first, the PR changing `files`.
    fn unread(&self, files: &[FileDiff]) -> impl Iterator<Item = String> {
        let points: String = self
            .open_points()
            .into_iter()
            .map(|note| Quoted(note).to_string())
            .collect();
        let points = (!points.is_empty()).then(|| format!("open points of the repo's people:\n{}", points.trim_end()));
        let objections = self.objections();
        let objections = objections.map(|reviewers| format!("changes asked, with no verdict since: {reviewers}"));
        let owed = [points, objections, self.owed_checks()];
        owed.into_iter().flatten().chain(Guarded::stops(files))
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
    /// files. Refused for a change the owner merges, for a session that is no owner of the merge gate, and while one of
    /// its [`Company::stops`] stands.
    pub fn mergeable<'r>(
        &self,
        github: &impl GitHub,
        request: &'r MergeRequest,
        state: &State,
    ) -> Result<Mergeable<'r>, CompanyError> {
        self.company_merges(github, request, state)?;
        self.may_merge(&request.pr)?;
        let stops = self.stops(github, request, state)?;
        if let Some(refusal) = Stop::refusal(&stops, &request.pr) {
            return Err(refusal.into());
        }
        let method = self.method(request, &state.standing.merge)?;
        Ok(Mergeable { request, method })
    }

    /// All that keeps `request`'s PR from merging, whoever merges it, from `state` and what `github` tells of its
    /// reviews and files. For good: it is not open or at another head than `state`'s, and then nothing else is told;
    /// it is held back, stacked, or goes into a branch that is not the repo's default; GitHub blocks it; a person's
    /// changes request or the manager's changes at its head stand. To be read, and left out once `request` says it
    /// was: open points, a reviewer's standing changes, checks that failed or still run, and files whose change the
    /// owner allows. An error while GitHub has not worked out whether it merges and nothing else stops it for good.
    pub fn stops(
        &self,
        github: &impl GitHub,
        request: &MergeRequest,
        state: &State,
    ) -> Result<Vec<Stop>, CompanyError> {
        let MergeRequest { pr, sha, read, .. } = request;
        let Standing { ci, merge, .. } = &state.standing;
        if merge.state != PrState::Open {
            return Ok(vec![Stop::for_good(format!("{pr} is {}.", merge.state))]);
        }
        if ci.head != sha.as_str() {
            let why = format!("{pr} is at {}, not {sha}: read what changed first.", ci.head);
            return Ok(vec![Stop::for_good(why)]);
        }
        let mut stops = Vec::new();
        if ci.draft {
            let why = format!("{pr} is a draft: its author marks it ready.");
            stops.push(Stop::for_good(why));
        }
        if let Some(base) = &merge.stacked_on {
            stops.push(Stop::for_good(format!("{pr} merges after {base}, its base.")));
        }
        if !merge.into_default {
            stops.push(Stop::for_good(format!(
                "{pr} would merge into {}, not the repo's default branch: retarget it first.",
                ci.base
            )));
        }
        if state.held() {
            let why = format!("the manager holds {pr}: their changes stand at its head.");
            stops.push(Stop::for_good(why));
        }
        if merge.status == MergeStatus::Unknown && stops.is_empty() {
            return Err(CompanyError::Unsettled(pr.clone()));
        }
        let reviews = github.reviews(pr)?;
        let vetoers = GitHubReview::vetoers(&reviews);
        // An unstable PR merges: its checks are read below.
        if let Some(blocked) = Blocked::of(Some(merge)).filter(|blocked| *blocked != Blocked::CiRed) {
            let why = format!("{pr} does not merge: {blocked}.");
            match blocked {
                Blocked::Draft if ci.draft => {}                       // told above
                Blocked::ChangesRequested if !vetoers.is_empty() => {} // told below, by name
                Blocked::NeedsApproval => stops.push(Stop::new(StopKind::Approval, why)),
                _ => stops.push(Stop::for_good(why)),
            }
        }
        if !vetoers.is_empty() {
            stops.push(Stop::for_good(format!(
                "{} asked for changes on {pr}; each lifts it on GitHub first.",
                vetoers.join(", ")
            )));
        }
        if !read {
            let files = github.pr_files(pr)?;
            stops.extend(state.unread(&files).map(|why| Stop::new(StopKind::ToRead, why)));
        }
        Ok(stops)
    }

    /// How `request`'s PR merges: by a merge commit for a joint request, else as `build/approvals.toml` asks. Refused
    /// where its repo allows no such merge.
    fn method(&self, request: &MergeRequest, merge: &MergeState) -> Result<MergeMethod, Refusal> {
        let repo = &request.pr.repo;
        let (asked, by) = match request.joint {
            true => (AskedMethod::Merge, "a joint request"),
            false => (self.config.approvals.merge.method_of(repo), "build/approvals.toml"),
        };
        let method = merge.methods.choose(asked, merge.rebaseable);
        method.ok_or_else(|| Refusal::new(format!("{repo} allows no {asked}; {by} asks for one.")))
    }

    /// Refused where the merge table leaves `request`'s PR to the owner: for a file it changes, unless `state` holds the
    /// check an approve at the head lifts that with, or because GitHub lists only some of them.
    fn company_merges(&self, github: &impl GitHub, request: &MergeRequest, state: &State) -> Result<(), CompanyError> {
        let MergeRequest { pr, sha, .. } = request;
        let owners = |why: Critical| Refusal::new(format!("{OWNER} merges {pr} (build/approvals.toml): {why}."));
        let files = match github.pr_files(pr) {
            Err(GitHubError::Capped { .. }) => return Err(owners(Critical::Unlisted).into()),
            read => read?,
        };
        let changed: Vec<Changed<'_>> = files.iter().map(Changed::from).collect();
        let table = &self.config.approvals.merge;
        match table.ruling(&pr.repo, &changed, |role, check| state.said(sha, role, check)) {
            Ruling::Company => Ok(()),
            Ruling::Owner(why) => Err(owners(why).into()),
        }
    }

    /// Refused unless this session holds a position in the PR's task that owns the merge gate.
    fn may_merge(&self, pr: &PullRequestRef) -> Result<(), CompanyError> {
        let url = pr.to_string();
        let listing = self.store.tasks()?;
        let Some(task) = listing.task_of(&url) else {
            return Err(Refusal::new(format!("no task links {pr}; its author links it first: co pr link.")).into());
        };
        let owners = self
            .config
            .approvals
            .gate(GateName::Merge)
            .map(|gate| gate.owners.as_slice());
        let owners: Vec<&str> = owners.unwrap_or_default().iter().map(String::as_str).collect();
        self.member(task, &owners)?;
        Ok(())
    }
}
