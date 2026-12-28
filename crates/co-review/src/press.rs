//! The merge or the approval of a pull request as the owner reads it before a press: what it does, what to read first,
//! and what stops it.

use std::sync::OnceLock;

use co_core::{
    Critical,
    PrState,
    PullRequestRef,
    Ruling,
};
use co_github::{
    FileDiff,
    Gh,
    GitHub,
    MergeMethod,
    MergeStatus,
};
use co_messages::{
    button::{
        Act,
        Buttons,
        Doing,
        Shown,
        ShownPart,
        fixed::{
            Fixed,
            Look,
        },
    },
    queue::HeldPr,
};
use co_store::{
    store::ReadStore,
    task::{
        Carries,
        CarryError,
        ChangedPaths,
        Judge,
        NoReviews,
        Task,
        Tasks as _,
    },
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    merge::{
        MergeRequest,
        PartStop,
        Stop,
        StopKind,
    },
    plain::Plain as _,
    state::{
        Kept,
        State,
    },
};

/// What stands on the requests that a joint one brings in.
#[derive(Default)]
struct Parts {
    /// The members' holds on them.
    held: Vec<HeldPr>,
    /// Each whose task asks the owner, with that task.
    asking: Vec<String>,
    /// Each whose row the owner's stop holds, as a note.
    stopped: Vec<String>,
}

impl State {
    /// Why its repo takes no merge by `how`; none where it does.
    fn refuses(&self, pr: &PullRequestRef, how: MergeMethod) -> Option<String> {
        let merge = &self.standing.merge;
        let allowed = match how {
            MergeMethod::Rebase => merge.methods.rebase,
            MergeMethod::Merge => merge.methods.merge,
            MergeMethod::Squash => merge.methods.squash,
        };
        match how {
            _ if !allowed => Some(format!(
                "{} doesn't allow this kind of merge ({how}).",
                pr.repo
            )),
            // One in conflict can't be rebased either, and that is told as the conflict.
            MergeMethod::Rebase
                if !merge.rebaseable && merge.status != MergeStatus::Dirty =>
            {
                Some(format!(
                    "GitHub can't put {pr} on top of the branch it merges into. Its author has to update it."
                ))
            }
            _ => None,
        }
    }
}

impl<'a, S: AsRef<ReadStore>> Company<'a, S> {
    /// The merge of `pr` as GitHub shows it now: its head, its base, and the method the company asks for there. With
    /// `approves` the owner's approval goes first, but on a pull request of their own, which GitHub lets nobody approve.
    pub fn merge_of(
        &mut self,
        github: &impl GitHub,
        pr: &PullRequestRef,
        approves: bool,
    ) -> Result<Act, CompanyError> {
        let standing = self.state(github, pr)?.standing;
        let request = MergeRequest {
            pr: pr.clone(),
            sha: standing.ci.head,
            joint: false,
            unnamed: None,
            read: None,
            decision: None,
            reverts: None,
        };
        Ok(Act::Merge {
            how: self.method(&request, &standing.merge)?,
            pr: request.pr,
            head: request.sha,
            approves: approves && !standing.ci.opener.is_owner(),
            base: standing.ci.base,
        })
    }

    /// The approval of `pr` at the commit it ends at now.
    pub fn approval_of(
        &mut self,
        github: &impl GitHub,
        pr: &PullRequestRef,
    ) -> Result<Act, CompanyError> {
        let standing = self.state(github, pr)?.standing;
        Ok(Act::Approve {
            pr: pr.clone(),
            head: standing.ci.head,
        })
    }

    /// What the owner reads of the requests that `request` joins. Nothing tells a press that it is of a joint request but
    /// the parts its head holds.
    fn parts(
        &self,
        github: &impl GitHub,
        request: MergeRequest,
    ) -> Result<Parts, CompanyError> {
        let mut parts = Parts::default();
        // Its description is read from GitHub only where a hold may stand, a stop does or a task asks at all.
        if !self.holds.may_be()
            && self.staff()?.hold.is_none()
            && self
                .store
                .as_ref()
                .tasks()?
                .iter()
                .all(Task::merges_without_owner)
        {
            return Ok(parts);
        }
        for stop in self.stopped_parts(
            github,
            &MergeRequest {
                joint: true,
                ..request
            },
        )? {
            match stop {
                PartStop::Held(hold) => parts.held.push(hold),
                // The stop is the owner's own, and the press is too.
                PartStop::Stopped { part, .. } => {
                    parts.stopped.push(format!(
                        "It also brings in {part}, which belongs to work you stopped."
                    ));
                }
                PartStop::AsksOwner { part, task } => {
                    parts.asking.push(format!(
                        "{part}, which it joins: {}",
                        Critical::Task(task).plain()
                    ));
                }
            }
        }
        Ok(parts)
    }

    /// Any act as the owner reads it before a press, from what `github` tells now. `carry` says which approves count
    /// there; none where the store's pull requests are not GitHub's.
    pub fn look_at(
        &mut self,
        github: &'a Gh,
        carry: impl Carries<Error = CarryError> + 'a,
        buttons: &Buttons,
        act: &Act,
    ) -> Result<Look, CompanyError> {
        self.carry = Box::new(carry);
        match self.before_press(github, buttons, act)? {
            Some(look) => Ok(look),
            None => Ok(Fixed { github, buttons }.look(act)?),
        }
    }

    /// `act` as its owner reads it before a press, from what `github` tells now; none for an act that is no pull
    /// request's. A merge has a button unless GitHub merges it for nobody: a draft is marked ready by the press, one in
    /// conflict merges once that is solved, and a rule of the branch and every stop of the company's own is a note there.
    /// An approval has one while the pull request is open at the act's head, and what keeps that from merging is read
    /// with it. A member's hold on the merged request itself is not told here, only one on a request it joins: whoever
    /// takes the press looks for the first.
    pub fn before_press(
        &mut self,
        github: &impl GitHub,
        buttons: &Buttons,
        act: &Act,
    ) -> Result<Option<Look>, CompanyError> {
        self.look_by(github, buttons, act, |company, pr| {
            company.state(github, pr).map(Some)
        })
    }

    /// [`Company::before_press`] by what was `kept` of GitHub's answers and by the `files` as it listed them: `github`
    /// is asked only for what neither tells. None where a verdict on the pull request was carried by nobody yet.
    pub fn kept_press<F: ChangedPaths, C: Carries>(
        &mut self,
        github: &impl GitHub,
        buttons: &Buttons,
        act: &Act,
        (kept, files): (Kept<'_, F, C>, Option<Vec<FileDiff>>),
    ) -> Result<Option<Look>, CompanyError> {
        self.look_by(github, buttons, act, |company, pr| {
            let Some(mut state) = company.kept_state(pr, kept)? else {
                return Ok(None);
            };
            state.files = OnceLock::from(files);
            company.judge_pin(github, pr, &state);
            Ok(Some(state))
        })
    }

    /// `act` as its owner reads it before a press, its pull request as `state` has it; none for an act that is no pull
    /// request's, and where `state` gives none.
    fn look_by(
        &mut self,
        github: &impl GitHub,
        buttons: &Buttons,
        act: &Act,
        state: impl FnOnce(&mut Self, &PullRequestRef) -> Result<Option<State>, CompanyError>,
    ) -> Result<Option<Look>, CompanyError> {
        let (pr, head, merges, approves) = match act {
            Act::Merge {
                pr,
                head,
                base,
                how,
                approves,
            } => (pr, head, Some((base, *how)), *approves),
            Act::Approve { pr, head } => (pr, head, None, true),
            Act::StartWorkflow { .. }
            | Act::Rerun { .. }
            | Act::Cancel { .. }
            | Act::ApproveRun { .. }
            | Act::PublishRelease { .. } => {
                return Ok(None);
            }
        };
        let Some(state) = state(self, pr)? else {
            return Ok(None);
        };
        if let Some(why) = state.left(pr, head) {
            let why = match state.standing.merge.state {
                PrState::Open => format!(
                    "{pr} has changed since this button was made: its newest commit is {}.",
                    state.standing.ci.head
                ),
                PrState::Merged | PrState::Closed => why,
            };
            return Ok(Some(Look::Stopped(vec![why])));
        }
        let request = MergeRequest {
            pr: pr.clone(),
            sha: head.clone(),
            joint: false,
            // No merge line comes to a press, so none can leave a run out.
            unnamed: Some(Vec::new()),
            read: None,
            decision: None,
            reverts: None,
        };
        let mut stops = self.stops(github, &request, &state)?;
        // A press marks a draft finished, of which the stops ask no lint.
        if state.standing.ci.draft && merges.is_some() {
            stops.extend(self.stop_of_lints(pr, head)?);
        }
        let files = state.files(github)?;
        let capped = files.is_none();
        let files = files.unwrap_or_default();
        let approvers = &state.approved.by;
        let mut notes = Vec::new();
        if approvers.is_empty() {
            notes.push("No approval counts for this version yet.".to_owned());
        }
        let mut blocks = Vec::new();
        for Stop { kind, why } in stops {
            match kind {
                StopKind::ForGood => blocks.push(why),
                StopKind::Conflict if merges.is_some() => {
                    notes.push(format!(
                        "{why} If you press now, it merges by itself once that is solved."
                    ));
                }
                StopKind::Conflict => blocks.push(why),
                StopKind::Approval if approves => {} // the press gives it
                StopKind::Approval | StopKind::Rule | StopKind::Denied
                    if merges.is_some() =>
                {
                    notes.push(format!(
                        "{why} If you press, we try to merge it anyway; GitHub may refuse."
                    ));
                }
                StopKind::Approval | StopKind::Rule | StopKind::Denied => {
                    blocks.push(why)
                }
                StopKind::Draft if merges.is_some() => {
                    notes.push(format!(
                        "The author of {pr} hasn't marked it finished. If you press, it is marked finished and merged."
                    ));
                }
                // A team lead's word lets a file pass, no press does.
                StopKind::Lints | StopKind::Unread if merges.is_some() => {
                    blocks.push(why)
                }
                StopKind::Review if approvers.is_empty() => {} // told above
                StopKind::Held if merges.is_some() => {} // told where the press is taken
                StopKind::Draft
                | StopKind::Held
                | StopKind::Unread
                | StopKind::Lints
                | StopKind::Company
                | StopKind::Owners(_)
                | StopKind::Bond(_)
                | StopKind::Review
                | StopKind::Run
                | StopKind::ToRead
                | StopKind::Checks => notes.push(why),
            }
        }
        if state.standing.merge.status == MergeStatus::Unknown {
            notes.push(format!("GitHub is still checking {pr} for conflicts."));
        }
        if capped {
            notes.push(format!(
                "{pr} changes more files than GitHub lists, so we haven't seen them all."
            ));
        }
        let by_itself = state.standing.merge.by_itself;
        let mut why = Vec::new();
        match merges {
            Some((base, how)) => {
                if state.standing.ci.base != *base {
                    why.push(format!(
                        "{pr} now merges into {}. When we asked you, it was {base}.",
                        state.standing.ci.base
                    ));
                }
                why.extend(blocks);
                why.extend(state.refuses(pr, how));
                if approves && by_itself {
                    why.push(format!(
                        "This button is the wrong one: your approval alone would merge {pr}. It needs an approval's button."
                    ));
                }
            }
            None => {
                notes.extend(blocks);
                if let Err(why) = &state.holds {
                    notes.push(format!(
                        "We can't tell right now whether {pr} is on hold: {why}"
                    ));
                }
            }
        }
        if approves && state.standing.ci.opener.is_owner() {
            why.push(format!(
                "You opened {pr}, and GitHub lets nobody approve their own."
            ));
        }
        let Parts {
            held,
            asking,
            stopped,
        } = self.parts(github, request)?;
        if merges.is_some() && !held.is_empty() {
            return Ok(Some(Look::Held { by: held, why }));
        }
        if !why.is_empty() {
            return Ok(Some(Look::Stopped(why)));
        }
        notes.extend(HeldPr::closes(&held));
        notes.extend(stopped);

        let paths: Vec<String> = files
            .iter()
            .flat_map(FileDiff::paths)
            .map(str::to_owned)
            .collect();
        let says = buttons.meaning(Doing::Merge {
            repo: &pr.repo,
            branch: &state.standing.ci.base,
            paths: &paths,
        });
        let ci = &state.standing.ci;
        let mut more = vec![ShownPart::new("Opened by", &ci.opener)];
        if !capped {
            more.push(ShownPart::new("Files", files.len()));
        }
        if merges.is_none() {
            more.push(ShownPart::new("Goes into", &ci.base));
        }
        if !approvers.is_empty() {
            more.push(ShownPart::new("Approved by", approvers.join(", ")));
        }
        let table = &self.config.approvals.merge;
        let judge = Judge { table, github };
        let pin = |_: &[FileDiff]| state.pin(github, table, &NoReviews).cloned();
        let mut needs = match judge.ruled(pr, &state.approved.said, Some(files), pin)? {
            Ruling::Owner(why) => vec![why.plain()],
            Ruling::Company => Vec::new(),
        };
        needs.extend(asking);
        if !needs.is_empty() {
            more.push(ShownPart::new("It needs you for", needs.join(" ")));
        }
        if merges.is_none() && by_itself {
            let lands = "If you approve, GitHub merges it by itself once nothing else is missing.";
            notes.push(lands.to_owned());
        }
        let shown = Shown::of(act.clone(), more, says, notes);
        Ok(Some(Look::Ready(Box::new(shown))))
    }
}
