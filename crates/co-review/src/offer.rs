//! What a merge line gives the owner to press, once nothing but the owner's own word is missing to the merge.

use co_core::details::{Choice, Details, His, Say};
use co_core::{At, PrState, PullRequestRef, Refusal, Ruling, Sha, ShortSha as _, TaskId};
use co_github::{GitHub, MergeStatus, RequiredChecks};
use co_messages::button::fixed::Look;
use co_messages::button::{Act, Buttons};
use co_messages::messages::record::MergeLine;
use co_messages::msg::merge::{Offer, Whose};
use co_store::store::ReadStore;
use co_store::task::Tasks as _;

use crate::company::{Company, CompanyError};
use crate::merge::{MergeRequest, StopKind};

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Whose merge `line` asks for, as `github` and the store tell it now. A line counts where the request's own author
    /// sent it for the commit the request ends at. A joint request is nobody's here: it carries what each of its parts
    /// needs.
    pub fn whose(&mut self, github: &impl GitHub, buttons: &Buttons, line: &MergeLine) -> Result<Whose, CompanyError> {
        let pr = &line.pr;
        let listing = self.store.as_ref().tasks()?;
        let Some(task) = listing
            .task_of(&pr.into())
            .filter(|task| task.prs.get(pr) == Some(&line.by))
        else {
            return Ok(Whose::NotYet);
        };
        let task: TaskId = task.id.parse().map_err(|e| Refusal::new(format!("{pr}: {e}")))?;
        let Ok(sha) = line.sha.parse::<Sha>() else {
            return Ok(Whose::NotYet);
        };
        if self.staff()?.hold.is_some() {
            return Ok(Whose::Untold);
        }
        if line.joint || !Self::is_next(github, line)? {
            return Ok(Whose::NotYet);
        }
        let state = self.state(github, pr)?;
        state.holds.as_ref().map_err(Refusal::clone)?;
        if state.left(pr, &sha).is_some() {
            return Ok(Whose::NotYet);
        }
        let Ruling::Owner(why) = self.ruling(github, pr, &state)? else {
            return Ok(Whose::Company);
        };
        if state.standing.merge.status == MergeStatus::Unknown {
            return Ok(Whose::Untold);
        }
        let request = MergeRequest {
            pr: pr.clone(),
            sha: sha.clone(),
            joint: false,
            unnamed: line.unnamed.clone(),
            read: None,
            decision: None,
        };
        let stops = self.stops(github, &request, &state)?;
        let standing = &state.standing;
        let checks = standing.ci.required_checks();
        // Where GitHub runs no check, the runs that the line names stand for them, and `stops` tells one left out.
        let unchecked = match &checks {
            RequiredChecks::Absent(required) => {
                !required.is_empty() || !self.config.approvals.merge.asks_runs(&pr.repo)
            }
            _ => false,
        };
        if unchecked || stops.iter().any(|stop| stop.kind != StopKind::Approval) {
            return Ok(Whose::NotYet);
        }
        let approves = !stops.is_empty();
        // GitHub merges it by itself then, and a merge's button would come second.
        let act = match approves && standing.merge.by_itself {
            true => self.approval_of(github, pr)?,
            false => self.merge_of(github, pr, approves)?,
        };
        let ready = matches!(self.before_press(github, buttons, &act)?, Some(Look::Ready(_)));
        if *act.head() != sha || !ready {
            return Ok(Whose::NotYet);
        }
        let title = github.settlements(std::slice::from_ref(pr))?.remove(pr);
        let title = title.map(|read| read.title).filter(|title| !title.outside);
        let offer = Offer {
            what: Self::asks(pr, title.map(|title| title.text)),
            recommend: Self::say("yes")?,
            details: Read {
                line,
                act: &act,
                at: state.at,
                checks,
            }
            .details(task, Self::plain(why))?,
            act,
        };
        Ok(Whose::Owner(Box::new(offer)))
    }

    /// Whether each request that `line` puts before its own is merged.
    fn is_next(github: &impl GitHub, line: &MergeLine) -> Result<bool, CompanyError> {
        let first: Vec<PullRequestRef> = line.first().cloned().collect();
        if first.is_empty() {
            return Ok(true);
        }
        let states = github.pr_states(&first)?;
        Ok(first.iter().all(|other| states.get(other) == Some(&PrState::Merged)))
    }

    /// What the owner is to do for `pr`, whose title is `title`; without one where a stranger wrote it.
    fn asks(pr: &PullRequestRef, title: Option<String>) -> String {
        match title {
            Some(title) => format!("Merge {pr}: \u{201c}{title}\u{201d}"),
            None => format!("Merge {pr}"),
        }
    }

    fn say(text: &str) -> Result<Say, Refusal> {
        text.parse()
            .map_err(|e| Refusal::new(format!("the answer {text:?}: {e}")))
    }
}

/// What was read of a request before its merge went to the owner.
struct Read<'r> {
    line: &'r MergeLine,
    act: &'r Act,
    /// When.
    at: At,
    checks: RequiredChecks,
}

impl Read<'_> {
    /// What the owner reads beside the act, which is the owner's for `why`. It stays as written, so what may change
    /// says when it was so.
    fn details(&self, task: TaskId, why: String) -> Result<Details, Refusal> {
        let Read { line, act, at, checks } = self;
        let at = at.civil().strftime("%-d %B %Y at %H:%M");
        let follows = match act {
            Act::Approve { .. } => "It is approved, and GitHub merges it.",
            _ => "It merges.",
        };
        let choice = |say: &str, then: &str| -> Result<Choice, Refusal> {
            Ok(Choice {
                say: <Company<'_>>::say(say)?,
                then: then.to_owned(),
                replaces: None,
            })
        };
        Ok(Details {
            task: Some(task),
            step: format!(
                "On {at} its reviews approved commit {}. Its checks: {checks}.",
                act.head().as_str().short_sha()
            ),
            why: match line.by_itself {
                Some(_) => "Its author asks for this merge, and says that nothing else has to happen first.",
                None => "Its author asks for this merge. Their line does not say whether something else has to happen first.",
            }
            .to_owned(),
            act: vec![format!("Press the button. {follows}")],
            because: format!("On {at} each review it needs approved this commit, and nobody held it."),
            choices: vec![choice("yes", follows)?, choice("no", "It stays open.")?],
            takes: "One press.".to_owned(),
            by: Some("It names no date.".to_owned()),
            undo: "A new pull request takes the change back. What it did until then stays done.".to_owned(),
            holds: Vec::new(),
            his: Some(His::Act(why)),
        })
    }
}
