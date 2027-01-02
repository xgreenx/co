//! The approval that a manager's `co pr merge` gives from the owner's account ahead of its merge, where GitHub lacks
//! that alone and the company names the repository for it.

use std::{
    fmt,
    slice,
};

use co_core::{
    Account,
    Decision,
    Doer,
    MANAGER,
    Message,
    PrState,
    RoleKey,
    Sha,
    company::OWNER,
};
use co_github::{
    Answers,
    Before,
    GitHubReview,
    MergeState,
};
use co_store::store::{
    Store,
    Write,
};

use super::{
    Act,
    ActError,
    Acting,
    AskedAt,
    Blocked,
    Company,
    CompanyError,
    GitHub,
    MergeMethod,
    MergeRequest,
    MergeStatus,
    Merged,
    Merging,
    Reading,
    Refusal,
    Seen,
    State,
    Stop,
    StopKind,
    Tasks as _,
    Yes,
    called,
};
use crate::answers::NoCallers;

/// A request that every look found ready for the approval.
struct Approvable {
    /// Where it stands.
    state: State,
    /// The task that links it.
    task: String,
    /// The owner's yes, where the merge is theirs; none where the merge table leaves it to the company.
    yes: Option<Yes>,
}

/// An approval that was started.
struct Given<'r> {
    request: &'r MergeRequest,
    act: Act,
    before: Before,
    task: String,
}

impl MergeRequest {
    /// The refusal of [`Stop::refusal`], with the command that goes on where its merger only has to read.
    fn asks_to_read(&self, stops: &[Stop], looked: Reading) -> Option<Refusal> {
        let refusal = Stop::refusal(stops, &self.pr, looked)?;
        if stops.iter().any(|stop| stop.kind.stands()) {
            return Some(refusal);
        }
        let decision = self.decision.map(|id| format!(" --decision {id}"));
        Some(Refusal::new(format!(
            "{}\nThe whole command: `co pr merge {} --at {}{} --read {looked}`",
            refusal.reason(),
            self.pr,
            self.sha,
            decision.unwrap_or_default()
        )))
    }

    fn unapproved(&self, why: impl fmt::Display) -> Refusal {
        Refusal::new(format!(
            "{} is not approved from {OWNER}'s account: {why}.",
            self.pr
        ))
    }
}

impl Company<'_, Store> {
    /// Approves `request` from the owner's account and merges it; none where the company names its repository for no
    /// such approval, or where GitHub, as `state` has it, asks for none. An approval whose merge then stops is taken
    /// back. `announce` hears of the merge as it is about to start.
    pub(crate) fn merged_with_approval<G: GitHub, A: Acting>(
        &mut self,
        by: &Merging<'_, G, A>,
        request: &MergeRequest,
        state: Option<&State>,
        announce: impl Fn(&MergeRequest, MergeMethod),
    ) -> Option<Result<Merged, Refusal>> {
        let named = by.acts.approves_as_owner().contains(&request.pr.repo);
        let asks = state.is_some_and(State::asks_approval);
        (named && asks).then(|| self.approve_and_merge(by, request, announce))
    }

    fn approve_and_merge<G: GitHub, A: Acting>(
        &mut self,
        by: &Merging<'_, G, A>,
        request: &MergeRequest,
        announce: impl Fn(&MergeRequest, MergeMethod),
    ) -> Result<Merged, Refusal> {
        let MergeRequest { pr, sha, .. } = request;
        let refused = |why: ActError| request.unapproved(why);
        let reserved = by.acting.reserve(pr).map_err(refused)?;
        // What was read before may be another run's past.
        let Approvable { state, task, yes } = self.approvable(by, request)?;
        if !state.asks_approval() {
            return Err(request
                .unapproved("GitHub asks for no approval any more; merge it again"));
        }
        if self.approval_stands(by.github, request)? {
            return Err(request.unapproved(format!(
                "one stands at {sha}, and GitHub still asks for another"
            )));
        }
        // Checked ahead of the approval, so faulty files are never approved, nor what waits for an answer; `land` looks
        // again, as main may move.
        self.files_pass(by, request)?;
        by.asked(request)?;
        let act = Act::Approve {
            pr: pr.clone(),
            head: sha.clone(),
        };
        let owner = Doer::Account(Account::Owner);
        let before = by.acting.before(&act, &owner, false).map_err(refused)?;
        self.unstopped(by.github, request, yes.as_ref())?;
        let ground = match &yes {
            Some(yes) => yes.to_string(),
            None => "build/approvals.toml leaves it to the company".to_owned(),
        };
        let given = Given {
            request,
            act,
            before,
            task,
        };
        self.records(
            &given,
            &format!("`co pr merge` approves {sha} from {OWNER}'s account and merges it: {ground}."),
        )?;
        let (seen, first) = by.started(&given.act, &owner, &given.before);
        let merged = match seen {
            Seen::Done { .. } => self.merge_approved(by, request, announce),
            Seen::NotDone { why } | Seen::Waits { why, .. } => {
                self.records(&given, &format!("It was not approved: {why}."))?;
                return Err(request.unapproved(why));
            }
            Seen::Unknown { why, .. } | Seen::Runs { link: why, .. } => Err(request
                .unapproved(format!(
                    "whether it is, GitHub doesn't tell: {}",
                    first.unwrap_or(why)
                ))),
        };
        let merged = merged
            .map(|merged| Merged {
                approved: true,
                ..merged
            })
            .map_err(|why| self.taken_back(by, &given, &why));
        drop(reserved);
        merged
    }

    /// The merge of `request` after its approval, which is judged anew from the start.
    fn merge_approved<G: GitHub, A: Acting>(
        &mut self,
        by: &Merging<'_, G, A>,
        request: &MergeRequest,
        announce: impl Fn(&MergeRequest, MergeMethod),
    ) -> Result<Merged, Refusal> {
        let one = slice::from_ref(&request.pr);
        // Every required check passed before the approval, so one that GitHub still names is its look from before.
        let late = |merge: &MergeState| {
            merge.status == MergeStatus::Unknown
                || matches!(
                    merge.button(),
                    Some(Blocked::NeedsApproval | Blocked::RequiredCheck)
                )
        };
        let settled = || {
            let states = by.github.merge_states(one).and_then(Answers::whole);
            states.is_ok_and(|states| !states.values().any(late))
        };
        if !settled() {
            by.again.until(settled);
        }
        let Approvable { state, .. } = self.approvable(by, request)?;
        if !self.approval_stands(by.github, request)? {
            return Err(Refusal::new(format!(
                "{} is not merged: its approval is gone again.",
                request.pr
            )));
        }
        let mergeable = self.mergeable(by.github, request, &state)?;
        self.land(by, mergeable, announce)
    }

    /// Whether an approval from the owner's account stands at the commit that `request` names.
    fn approval_stands(
        &self,
        github: &impl GitHub,
        request: &MergeRequest,
    ) -> Result<bool, CompanyError> {
        let reviews = github.reviews(&request.pr)?;
        Ok(reviews
            .iter()
            .any(|review: &GitHubReview| review.owners_at(&request.sha)))
    }

    /// `request` as it stands now, refused unless GitHub's approval is all that it may lack: whoever asks is the
    /// manager; nothing else stops its merge, what a merger only reads or is told among it; each reviewer's last word
    /// is an approve of this very commit; no check failed or runs there, whatever the merger read; the merge table leaves it to the company, or the owner's yes links it; and
    /// GitHub's own record of the commit bears it out.
    fn approvable<G: GitHub, A>(
        &mut self,
        by: &Merging<'_, G, A>,
        request: &MergeRequest,
    ) -> Result<Approvable, CompanyError> {
        let github = by.github;
        let MergeRequest { pr, sha, .. } = request;
        let no = |why: String| CompanyError::from(request.unapproved(why));
        if request.reverts.is_some() {
            return Err(no("it takes another one back".to_owned()));
        }
        let state = self.state(github, pr)?;
        if state.is_joint(github)? {
            return Err(no("it is a joint request".to_owned()));
        }
        let listing = self.store.as_ref().tasks()?;
        let task = self.linking(&listing, pr)?;
        self.member(task, &[MANAGER])?;
        self.may_merge(pr)?;
        state.holds.as_ref().map_err(Refusal::clone)?;
        let mut stops = self.stops(github, request, &state)?;
        stops.retain(|stop| stop.kind != StopKind::Approval);
        if let Some(refusal) = request.asks_to_read(&stops, state.at.into()) {
            return Err(refusal.into());
        }
        if let Some(stop) = stops.into_iter().next() {
            return Err(no(stop.why.trim_end_matches('.').to_owned()));
        }
        let asked = AskedAt {
            task_id: &task.id,
            pr,
            sha,
            callers: &NoCallers,
            linted: None,
            kept: None,
        };
        if let Some(waits) = self.unjudged(github, asked)? {
            return Err(no(waits.why));
        }
        if let Some(unfitting) = self.unfitting(github, asked)?.into_iter().next() {
            return Err(no(unfitting.why));
        }
        if let Some(why) = state.approved_elsewhere(sha) {
            return Err(no(why));
        }
        if let Some(checks) = state.owed_checks() {
            return Err(no(checks.to_string()));
        }
        // GitHub lets nobody approve their own request, and an outside author's stays with a person.
        if !state.standing.ci.opener.is_app() {
            return Err(no(format!("{} opened it", state.standing.ci.opener)));
        }
        let yes = self.yes_by_table(github, request, &state)?;
        if let Some((why, decision)) = yes
            .as_ref()
            .and_then(|yes| Some((yes.to_read(request.read_decision())?, yes.decision)))
        {
            let looked = Reading {
                at: state.at,
                decision: Some(decision),
            };
            let to_read = [Stop::new(StopKind::ToRead, why)];
            if let Some(refusal) = request.asks_to_read(&to_read, looked) {
                return Err(refusal.into());
            }
        }
        let named = by.acts.passed_checks(&pr.repo);
        let record = github.head_record(pr)?;
        record
            .proves(sha, named)
            .map_err(|why| no(why.to_string()))?;
        Ok(Approvable {
            task: task.id.clone(),
            state,
            yes,
        })
    }

    /// Writes `text` into the thread of the request that `given` approves.
    fn records(&mut self, given: &Given<'_>, text: &str) -> Result<(), Refusal> {
        let said = Message {
            subject: (&given.request.pr).into(),
            sha: given.request.sha.clone(),
            role: RoleKey::from(MANAGER),
            required: [].into(),
            name: String::new(),
        };
        let store = self.store;
        store
            .write(|write: &mut Write<'_>| {
                self.append(write, &given.task, said.clone().into(), Some(text))
            })
            .map_err(|why: CompanyError| {
                given.request.unapproved(format!(
                    "its thread can't be written: {}",
                    Refusal::from(why).reason()
                ))
            })?;
        Ok(())
    }

    /// `why` the merge stopped, once the approval that `given` started is taken back; where that fails, with the commit
    /// that stays approved. One that GitHub shows as merged keeps it.
    fn taken_back<G: GitHub, A: Acting>(
        &mut self,
        by: &Merging<'_, G, A>,
        given: &Given<'_>,
        why: &Refusal,
    ) -> Refusal {
        let MergeRequest { pr, sha, .. } = given.request;
        let merged = by
            .github
            .merge_states(slice::from_ref(pr))
            .and_then(Answers::whole)
            .is_ok_and(|states| {
                states
                    .get(pr)
                    .is_some_and(|merge| merge.state == PrState::Merged)
            });
        let ends = match merged {
            true => format!("GitHub shows {pr} as merged now, so its approval stays."),
            false => match by.acting.withdraw(&given.act) {
                Ok(()) => format!(
                    "The approval of {sha} that `co` gave from {OWNER}'s account stands no more."
                ),
                Err(error) => format!(
                    "{sha} STAYS APPROVED from {OWNER}'s account, so anybody who may merge there can merge it: {error}. \
                     Dismiss that approval on {pr} now."
                ),
            },
        };
        let entry = format!("{} {ends}", why.reason());
        let unwritten = self.records(given, &entry).err();
        let unwritten = unwritten
            .map(|why| format!("\n{}", why.reason()))
            .unwrap_or_default();
        Refusal::new(format!("{}\n{ends}{unwritten}", why.reason()))
    }
}

impl State {
    /// Whether an approval is what GitHub says it lacks.
    pub(crate) fn asks_approval(&self) -> bool {
        self.standing.merge.button() == Some(Blocked::NeedsApproval)
    }

    /// The reviewers whose last word is no approve of `head` itself, one carried to it from an older commit among them;
    /// none where each approved it.
    fn approved_elsewhere(&self, head: &Sha) -> Option<String> {
        let others: Vec<String> = self
            .counted()
            .filter(|verdict| {
                verdict.decision != Decision::Approve
                    || verdict.sha.as_ref() != Some(head)
            })
            .map(|verdict| format!("{} {}", called(verdict.role.as_str()), verdict.by))
            .collect();
        (!others.is_empty())
            .then(|| format!("not approved at this very commit by {}", others.join(", ")))
    }
}
