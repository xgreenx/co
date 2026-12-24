//! What a merge line gives the owner to press, once nothing but the owner's own word is missing to the merge.

use co_core::details::{Choice, Details, His, Say};
use co_core::{PullRequestRef, Refusal, Ruling, Sha, ShortSha as _, TaskId};
use co_github::{GitHub, MergeStatus, RequiredChecks};
use co_messages::button::fixed::Look;
use co_messages::button::{Act, Buttons};
use co_messages::messages::record::MergeLine;
use co_messages::msg::merge::{Offer, Whose};
use co_store::task::Tasks as _;

use crate::company::{Company, CompanyError};
use crate::merge::{MergeRequest, StopKind};

impl Company<'_> {
    /// Whose merge `line` asks for, as `github` and the store tell it now. A line counts where the request's own author
    /// sent it for the commit the request ends at. A joint request is nobody's here: it carries what each of its parts
    /// needs.
    pub fn whose(&mut self, github: &impl GitHub, buttons: &Buttons, line: &MergeLine) -> Result<Whose, CompanyError> {
        let pr = &line.pr;
        let url = pr.to_string();
        let listing = self.store.tasks()?;
        let Some(task) = listing
            .task_of(&url)
            .filter(|task| task.prs.get(&url) == Some(&line.by))
        else {
            return Ok(Whose::NotYet);
        };
        let task: TaskId = task.id.parse().map_err(|e| Refusal::new(format!("{url}: {e}")))?;
        let Ok(sha) = line.sha.parse::<Sha>() else {
            return Ok(Whose::NotYet);
        };
        if line.joint {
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
        let request = MergeRequest {
            pr: pr.clone(),
            sha: sha.clone(),
            joint: false,
            unnamed: line.unnamed.clone(),
            read: None,
        };
        let stops = self.stops(github, &request, &state)?;
        let standing = &state.standing;
        if stops.iter().any(|stop| stop.kind != StopKind::Approval)
            || standing.merge.status == MergeStatus::Unknown
            || matches!(standing.ci.required_checks(), RequiredChecks::Absent(_))
        {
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
            details: Self::details(task, &act, Self::plain(why))?,
            act,
        };
        Ok(Whose::Owner(Box::new(offer)))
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

    /// What the owner reads beside `act`, which is the owner's for `why`.
    fn details(task: TaskId, act: &Act, why: String) -> Result<Details, Refusal> {
        let follows = match act {
            Act::Approve { .. } => "It is approved, and GitHub merges it.",
            _ => "It merges.",
        };
        let choice = |say: &str, then: &str| -> Result<Choice, Refusal> {
            Ok(Choice {
                say: Self::say(say)?,
                then: then.to_owned(),
                replaces: None,
            })
        };
        Ok(Details {
            task: Some(task),
            step: format!(
                "Its reviews are done and its checks passed at commit {}.",
                act.head().as_str().short_sha()
            ),
            why: "Nothing but your word is missing to this merge, which its author asks for.".to_owned(),
            act: vec![format!("Press the button. {follows}")],
            because: "Each review it needs approves this commit, and nobody holds it.".to_owned(),
            choices: vec![choice("yes", follows)?, choice("no", "It stays open.")?],
            takes: "One press.".to_owned(),
            by: Some("It names no date.".to_owned()),
            undo: "A new pull request takes the change back. What it did until then stays done.".to_owned(),
            holds: Vec::new(),
            his: Some(His::Act(why)),
        })
    }
}
