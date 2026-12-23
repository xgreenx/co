//! `co pr merge`: a PR merged at the head its merger names, once what a merge can miss is read: an open point of a
//! person, a failed check, a hold, a head that moved.

use co_core::company::OWNER;
use co_core::{
    AskedMethod, At, Changed, Critical, Decision, GateName, MANAGER, PrState, PullRequestRef, Refusal, Ruling, Sha,
};
use co_github::{
    AskAgain, FileDiff, GitHub, GitHubError, GitHubReview, MergeMethod, MergeState, MergeStatus, Merger, Note,
    RollupState,
};
use co_ledger::needs::Blocked;
use co_store::task::Tasks;

use crate::company::{Company, CompanyError};
use crate::holds::Held;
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
    /// The moment its merger read it, as the refusal of an earlier call printed it: what stopped that call stops this
    /// one no more, and what came at that moment or later does.
    pub read: Option<At>,
}

impl MergeRequest {
    /// The look its merger read, at `now`; none for a moment that has not come, which no look had.
    fn look(&self, now: At) -> Option<At> {
        self.read.filter(|read| *read <= now)
    }
}

/// What lifts a [`Stop`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopKind {
    /// GitHub merges it only once this has changed: the PR, its base, or what a rule of the branch asks for.
    ForGood,
    /// Its author marks it ready.
    Draft,
    /// Who holds it, or the manager, lets it go.
    Held,
    /// The company's own rule, which the owner's press passes.
    Company,
    /// The approval GitHub asks for.
    Approval,
    /// An approve of each review group its change needs.
    Review,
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

    fn company(why: String) -> Stop {
        Stop::new(StopKind::Company, why)
    }

    /// The refusal of `pr`'s merge by `stops`, read at `looked`: the first one reading does not lift, else all of them
    /// to be read. None without a stop.
    fn refusal(stops: &[Stop], pr: &PullRequestRef, looked: At) -> Option<Refusal> {
        if let Some(stop) = stops.iter().find(|stop| stop.kind != StopKind::ToRead) {
            return Some(Refusal::new(stop.why.clone()));
        }
        let why: Vec<&str> = stops.iter().map(|stop| stop.why.as_str()).collect();
        (!why.is_empty()).then(|| {
            Refusal::new(format!(
                "{pr} is not merged.\n{}\nRead each, then add --read {looked}.",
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

impl State {
    /// The points of the repo's people a merger answers or reads first: each newer than the last approval, and every
    /// one where no reviewer approved; those `seen` holds for are left out.
    fn open_points(&self, seen: impl Fn(At) -> bool) -> Vec<&Note> {
        let approvals = self.reviews.iter().flat_map(|(_, verdicts)| verdicts);
        let approved = approvals
            .filter(|verdict| verdict.decision == Decision::Approve)
            .map(|verdict| verdict.at)
            .max();
        let notes = self.standing.activity.notes.iter();
        notes
            .filter(|note| note.asks() && approved.is_none_or(|approved| note.at > approved) && !seen(note.at))
            .collect()
    }

    /// The reviewers whose last verdict asks for changes, each with the head it judged, but for those `seen` holds for.
    fn objections(&self, seen: impl Fn(At) -> bool) -> Option<String> {
        let last = self.reviews.iter().flat_map(|(_, verdicts)| verdicts);
        let named: Vec<String> = last
            .filter(|verdict| verdict.decision == Decision::Changes && !seen(verdict.at))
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

    /// Why `pr` is no longer open at `head`; none while it is.
    pub(crate) fn left(&self, pr: &PullRequestRef, head: &Sha) -> Option<String> {
        let Standing { ci, merge, .. } = &self.standing;
        match merge.state {
            PrState::Open if ci.head == head.as_str() => None,
            PrState::Open => Some(format!("{pr} is at {}, not {head}: read what changed first.", ci.head)),
            PrState::Merged | PrState::Closed => Some(format!("{pr} is {}.", merge.state)),
        }
    }

    /// What whoever merges reads first, but for what came before the look they `read`.
    pub(crate) fn unread(&self, read: Option<At>) -> impl Iterator<Item = String> {
        let seen = |at: At| read.is_some_and(|read| at < read);
        let points: String = self
            .open_points(seen)
            .into_iter()
            .map(|note| Quoted(note).to_string())
            .collect();
        let points = (!points.is_empty()).then(|| format!("open points of the repo's people:\n{}", points.trim_end()));
        let objections = self.objections(seen);
        let objections = objections.map(|reviewers| format!("changes asked, with no verdict since: {reviewers}"));
        // Any look read a check GitHub gives no time for.
        let checks = self.owed_checks().filter(|_| match self.standing.ci.last_owed {
            Some(owed) => !seen(owed),
            None => read.is_none(),
        });
        let owed = [points, objections, checks];
        owed.into_iter().flatten()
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
            _ if !failed.is_empty() && !ci.running.is_empty() => Some(format!(
                "failed checks: {}; still running: {}",
                failed.join(", "),
                ci.running.join(", ")
            )),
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
        &mut self,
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
            again.until(|| {
                let states = github.merge_states(&unsettled);
                states.is_ok_and(|states| states.values().all(|merge| merge.status != MergeStatus::Unknown))
            });
            looked = self.look(github, requests);
        }
        looked.into_iter().map(|looked| {
            let Looked {
                request,
                state,
                mergeable,
            } = looked;
            let merged = mergeable.map_err(Refusal::from).and_then(|mergeable| {
                self.unstopped(github, request)?;
                let method = mergeable.method();
                mergeable.merge(github).map(|()| method)
            });
            Attempt { request, state, merged }
        })
    }

    /// Where the PR of each of `requests` stands now, and whether it may merge.
    fn look<'r>(&mut self, github: &impl GitHub, requests: &'r [MergeRequest]) -> Vec<Looked<'r>> {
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
    fn unstopped(&mut self, github: &impl GitHub, request: &MergeRequest) -> Result<(), CompanyError> {
        let MergeRequest { pr, sha, .. } = request;
        let look = request.look(At::from(self.store.now()));
        self.may_merge(pr)?;
        if let Some(hold) = self.holds.on(pr)?.first() {
            return Err(Refusal::new(format!("Held while the merges ran: {}", Held(hold))).into());
        }
        let changes = self.reviews(pr)?.into_iter().flat_map(|(_, verdicts)| verdicts);
        let mut stops = changes.filter(|verdict| {
            let held = verdict.role == MANAGER && verdict.sha == sha.as_str();
            let read = look.is_some_and(|look| verdict.at < look);
            verdict.decision == Decision::Changes && (held || !read)
        });
        match stops.next() {
            Some(LastVerdict { role, by, .. }) => Err(Refusal::new(format!(
                "{pr} is not merged: {role} {by} asked for changes while the merges ran."
            ))
            .into()),
            None => match self.approved(github, pr, sha.as_str())?.lacks(pr) {
                Some(why) => Err(Refusal::new(format!("A review was taken back while the merges ran: {why}")).into()),
                None => Ok(()),
            },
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
        state.holds.as_ref().map_err(Refusal::clone)?;
        let stops = self.stops(github, request, state)?;
        // GitHub may name what it works out now beside these.
        let settled = state.standing.merge.status != MergeStatus::Unknown;
        let stands = |stop: &Stop| !matches!(stop.kind, StopKind::Review | StopKind::ToRead);
        if !settled && !stops.iter().any(stands) {
            return Err(CompanyError::Unsettled(request.pr.clone()));
        }
        if let Some(refusal) = Stop::refusal(&stops, &request.pr, state.at) {
            return Err(refusal.into());
        }
        let method = self.method(request, &state.standing.merge)?;
        Ok(Mergeable { request, method })
    }

    /// All that keeps `request`'s PR from merging, whoever merges it, from `state` and what `github` tells of its
    /// reviews. It is not open or at another head than `state`'s, and then nothing else is told; it is a draft,
    /// stacked, held by a member, or goes into a branch that is not the repo's default; GitHub blocks it; a person's
    /// changes request or the manager's changes at its head stand; a review group its change needs has not approved
    /// it. To be read, and left out where it is older than the moment `request` names: open points, a reviewer's
    /// standing changes, and checks that failed or still run.
    pub fn stops(
        &self,
        github: &impl GitHub,
        request: &MergeRequest,
        state: &State,
    ) -> Result<Vec<Stop>, CompanyError> {
        let MergeRequest { pr, sha, .. } = request;
        let Standing { ci, merge, .. } = &state.standing;
        if let Some(why) = state.left(pr, sha) {
            return Ok(vec![Stop::new(StopKind::ForGood, why)]);
        }
        let mut stops = Vec::new();
        if ci.draft {
            let why = format!("{pr} is a draft: its author marks it ready.");
            stops.push(Stop::new(StopKind::Draft, why));
        }
        if let Some(base) = &merge.stacked_on {
            stops.push(Stop::company(format!("{pr} merges after {base}, its base.")));
        }
        if !merge.into_default {
            stops.push(Stop::company(format!(
                "{pr} would merge into {}, not the repo's default branch: retarget it first.",
                ci.base
            )));
        }
        let holds = state.holds.iter().flatten();
        stops.extend(holds.map(|hold| Stop::new(StopKind::Held, Held(hold).to_string())));
        if state.held() {
            let why = format!("the manager holds {pr}: their changes stand at its head.");
            stops.push(Stop::company(why));
        }
        let reviews = github.reviews(pr)?;
        let vetoers = GitHubReview::vetoers(&reviews);
        let mut veto = StopKind::Company;
        // An unstable PR merges: its checks are read below.
        if let Some(blocked) = Blocked::of(Some(merge)).filter(|blocked| *blocked != Blocked::CiRed) {
            let why = format!("{pr} does not merge: {blocked}.");
            match blocked {
                Blocked::Draft if ci.draft => {} // told above
                Blocked::ChangesRequested if !vetoers.is_empty() => veto = StopKind::ForGood, // told below, by name
                Blocked::NeedsApproval => stops.push(Stop::new(StopKind::Approval, why)),
                Blocked::Draft => stops.push(Stop::new(StopKind::Draft, why)),
                _ => stops.push(Stop::new(StopKind::ForGood, why)),
            }
        }
        if !vetoers.is_empty() {
            let why = format!(
                "{} asked for changes on {pr}; each lifts it on GitHub first.",
                vetoers.join(", ")
            );
            stops.push(Stop::new(veto, why));
        }
        if let (Some(_), Some(why)) = (&state.reviews, state.approved.lacks(pr)) {
            stops.push(Stop::new(StopKind::Review, why));
        }
        stops.extend(
            state
                .unread(request.look(state.at))
                .map(|why| Stop::new(StopKind::ToRead, why)),
        );
        Ok(stops)
    }

    /// How `request`'s PR merges: by a merge commit for a joint request, else as `build/approvals.toml` asks. Refused
    /// where its repo allows no such merge.
    pub(crate) fn method(&self, request: &MergeRequest, merge: &MergeState) -> Result<MergeMethod, Refusal> {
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
        let MergeRequest { pr, .. } = request;
        let owners = |why: Critical| Refusal::new(format!("{OWNER} merges {pr} (build/approvals.toml): {why}."));
        let files = match github.pr_files(pr) {
            Err(GitHubError::Capped { .. }) => return Err(owners(Critical::Unlisted).into()),
            read => read?,
        };
        match self.ruling(pr, &files, state) {
            Ruling::Company => Ok(()),
            Ruling::Owner(why) => Err(owners(why).into()),
        }
    }

    /// Whose merge the change of `files` that `pr` makes at `state`'s head is.
    pub(crate) fn ruling(&self, pr: &PullRequestRef, files: &[FileDiff], state: &State) -> Ruling {
        let changed: Vec<Changed<'_>> = files.iter().map(Changed::from).collect();
        let table = &self.config.approvals.merge;
        table.ruling(&pr.repo, &changed, |role, check| state.approved.say(role, check))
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
