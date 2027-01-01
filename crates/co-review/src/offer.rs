//! What a merge line gives the owner to press, once nothing but the owner's own word is missing to the merge.

use co_core::{
    At,
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    Ruling,
    Sha,
    TaskId,
    details::{
        Choice,
        Details,
        His,
        Say,
    },
};
use co_github::{
    GitHub,
    MergeStatus,
    RequiredChecks,
};
use co_messages::{
    button::{
        Buttons,
        Shown,
        fixed::Look,
    },
    messages::record::MergeLine,
    msg::merge::{
        Decided,
        Judgement,
        Offer,
        Whose,
    },
};
use co_store::{
    store::ReadStore,
    task::{
        LinkedRequest,
        Tasks as _,
    },
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    decided::{
        Word,
        Yes,
    },
    merge::{
        Files,
        HeadFiles,
        MergeRequest,
        StopKind,
        Unlinted,
    },
    plain::Plain as _,
    tested::Tested,
};

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Whose merge `line` asks for, as `github` and the store tell it now. A line counts where the request's own author
    /// sent it for the commit the request ends at. A joint request is nobody's here, but for its lints: it carries what each
    /// of its parts needs. The files its merge makes are checked by `files` last, once nothing else keeps it off the owner's list.
    /// `as_owner` are the repositories where the company's merge gives the owner's approve too, by a decision of theirs.
    pub fn whose(
        &mut self,
        github: &impl GitHub,
        (buttons, as_owner): (&Buttons, &[Repo]),
        files: &dyn HeadFiles,
        line: &MergeLine,
    ) -> Result<Whose, CompanyError> {
        let pr = &line.pr;
        let listing = self.store.as_ref().tasks()?;
        let Some(task) = listing
            .task_of(&pr.into())
            .filter(|task| task.prs.get(pr) == Some(&line.by))
        else {
            return Ok(Whose::NotYet);
        };
        let held = self.staff()?.hold_of_merge(listing.iter(), pr).is_some();
        let named = task.request(pr).and_then(LinkedRequest::decision);
        let task: TaskId = task
            .id
            .parse()
            .map_err(|e| Refusal::new(format!("{pr}: {e}")))?;
        let Ok(sha) = line.sha.parse::<Sha>() else {
            return Ok(Whose::NotYet);
        };
        if held {
            return Ok(Whose::Untold);
        }
        if !Self::is_next(github, line)? {
            return Ok(Whose::NotYet);
        }
        let state = self.state(github, pr)?;
        state.holds.as_ref().map_err(Refusal::clone)?;
        if state.left(pr, &sha).is_some() {
            return Ok(Whose::NotYet);
        }
        let request = MergeRequest {
            pr: pr.clone(),
            sha: sha.clone(),
            unnamed: line.unnamed.clone(),
            read: None,
            decision: named,
            reverts: None,
        };
        let unsettled = state.standing.merge.status == MergeStatus::Unknown;
        match self.unlinted(github, &request, &state)? {
            Some(Unlinted::Alone) => return Ok(Whose::Unread),
            Some(Unlinted::Beside) if !unsettled => return Ok(Whose::NotYet),
            Some(Unlinted::Beside) => return Ok(Whose::Untold),
            None => {}
        }
        if state.is_joint(github)? {
            return Ok(Whose::NotYet);
        }
        let ruling = self.ruling(github, pr, &state)?;
        let word = match &ruling {
            Ruling::Company => return Ok(Whose::Company),
            // They judge the change itself, so no word on a decision is waited for.
            Ruling::Manager(_) => None,
            Ruling::Owner(_) => {
                match self.named_word(self.linking(&listing, pr)?, pr, &sha)? {
                    Some((_, Word::Unsaid(_))) => return Ok(Whose::NotYet),
                    word => word.map(|(_, word)| word),
                }
            }
        };
        if unsettled {
            return Ok(Whose::Untold);
        }
        let stops = self.stops(github, &request, &state)?;
        let standing = &state.standing;
        let checks = standing.ci.required_checks();
        // Where GitHub runs no check, the runs that passed on its files stand for them, and `stops` tells one that is owed.
        // Where none is asked for either, the settings check stands for them, once the settings take it and it is made below.
        let merge = &self.config.approvals.merge;
        let only_settings = matches!(checks, RequiredChecks::Absent(_))
            && !merge.asks_runs(&pr.repo)
            && !matches!(state.tests, Some(Tested::Passed { .. }));
        let unchecked = match &checks {
            RequiredChecks::Absent(required) => {
                !required.is_empty() || only_settings && !merge.takes_settings_check()
            }
            _ => false,
        };
        if unchecked || stops.iter().any(|stop| stop.kind != StopKind::Approval) {
            return Ok(Whose::NotYet);
        }
        let approves = !stops.is_empty();
        let gives_approval = as_owner.contains(&pr.repo) && state.asks_approval();
        if let Some(Word::Covers(yes)) = &word
            && (!approves || gives_approval)
        {
            return Ok(match Self::checked(files, &request, only_settings) {
                Ok(_) => Whose::Decided(Box::new(yes.into())),
                Err(kept) => kept,
            });
        }
        let why = match ruling {
            Ruling::Company => return Ok(Whose::Company),
            Ruling::Manager(judged) => {
                let Some(what) = &line.what else {
                    return Ok(Whose::Unsaid);
                };
                return Ok(match Self::checked(files, &request, only_settings) {
                    Ok(_) => Whose::Manager(Box::new(Judgement {
                        what: what.to_string(),
                        why: judged.to_string(),
                        lacks_approval: approves && !gives_approval,
                    })),
                    Err(kept) => kept,
                });
            }
            Ruling::Owner(why) => why,
        };
        // GitHub merges it by itself then, and a merge's button would come second. The owner can't approve their own.
        let approval_merges =
            approves && standing.merge.by_itself && !standing.ci.opener.is_owner();
        let act = match approval_merges {
            true => self.approval_of(github, pr)?,
            false => self.merge_of(github, pr, approves)?,
        };
        let Some(Look::Ready(shown)) = self.before_press(github, buttons, &act)? else {
            return Ok(Whose::NotYet);
        };
        if *act.head() != sha {
            return Ok(Whose::NotYet);
        }
        let Some(what) = &line.what else {
            return Ok(Whose::Unsaid);
        };
        let told = match Self::checked(files, &request, only_settings) {
            Ok(told) => told,
            Err(kept) => return Ok(kept),
        };
        // Only a passed settings check comes this far where it is the only one.
        let checks = match only_settings {
            true => "none on GitHub, and the check of the settings passed".to_owned(),
            false => checks.to_string(),
        };
        let offer = Offer {
            what: what.to_string(),
            recommend: Self::say("yes")?,
            details: Read {
                pr,
                shown: &shown,
                at: state.at,
                checks,
                told,
                against: word.as_ref().and_then(Word::against),
            }
            .details(task, why.plain())?,
            act,
        };
        Ok(Whose::Owner(Box::new(offer)))
    }

    /// What `files` tells of the files that the merge of `request` makes, where it tells something; else whose the merge is
    /// while they keep it. `only_settings`: no other check stands for them.
    fn checked(
        files: &dyn HeadFiles,
        request: &MergeRequest,
        only_settings: bool,
    ) -> Result<Option<String>, Whose> {
        match files.lets(request) {
            // The offer's checks say that it passed already.
            Ok(Files::Clean(_)) => Ok(None),
            Ok(Files::Pass(told)) => Ok(Some(told)),
            Ok(Files::Elsewhere) if only_settings => Err(Whose::NotYet),
            Ok(Files::Elsewhere) => Ok(None),
            Ok(Files::Faulty(why)) => Err(Whose::Faulty(why)),
            Ok(Files::Conflicts(_)) => Err(Whose::Untold),
            Err(error) => {
                tracing::warn!(%error, pr = %request.pr, "co_review::offer: the files of its merge are not checked");
                Err(Whose::Untold)
            }
        }
    }

    /// Whether each request that `line` puts before its own is merged.
    fn is_next(github: &impl GitHub, line: &MergeLine) -> Result<bool, CompanyError> {
        let first: Vec<PullRequestRef> = line.first().cloned().collect();
        if first.is_empty() {
            return Ok(true);
        }
        let states = github.pr_states(&first)?.whole()?;
        Ok(first
            .iter()
            .all(|other| states.get(other) == Some(&PrState::Merged)))
    }

    fn say(text: &str) -> Result<Say, Refusal> {
        text.parse()
            .map_err(|e| Refusal::new(format!("the answer {text:?}: {e}")))
    }
}

impl From<&Yes> for Decided {
    fn from(yes: &Yes) -> Decided {
        Decided {
            decision: yes.decision,
            settles: yes.settles.clone(),
            links: yes.links,
        }
    }
}

impl Word {
    /// Why it does not carry the merge, as the owner reads it; none while it may.
    fn against(&self) -> Option<String> {
        let why = match self {
            Word::Covers(_) | Word::Unsaid(_) => return None,
            Word::Void(_) => "it has ended or is for something else".to_owned(),
            Word::Denied(lacks) => {
                let denied = lacks.iter().filter(|lacks| lacks.is_denied());
                let denied: Vec<String> = denied.map(ToString::to_string).collect();
                denied.join("; ")
            }
        };
        Some(format!(
            "A decision of yours is named for it, but does not carry it: {why}."
        ))
    }
}

/// What was read of a request before its merge went to the owner.
struct Read<'r> {
    pr: &'r PullRequestRef,
    shown: &'r Shown,
    /// When.
    at: At,
    /// How its checks stand, in words.
    checks: String,
    /// What the check of the files its merge makes tells, where it tells something.
    told: Option<String>,
    /// Why the decision that it names does not carry the merge, in words; none where it names none.
    against: Option<String>,
}

impl Read<'_> {
    /// What the owner reads beside the act, which is the owner's for `why`. It stays as written, so what may change
    /// says when it was so.
    fn details(&self, task: TaskId, why: String) -> Result<Details, Refusal> {
        let Read {
            pr,
            shown,
            at,
            checks,
            told,
            against,
        } = self;
        let against = against
            .as_deref()
            .map_or(String::new(), |why| format!(" {why}"));
        let told = told
            .as_deref()
            .map_or(String::new(), |told| format!("\n\n{told}"));
        let at = at.civil().strftime("%-d %B at %H:%M");
        let choice = |say: &str, then: &str| -> Result<Choice, Refusal> {
            Ok(Choice {
                say: <Company<'_>>::say(say)?,
                then: then.to_owned(),
                replaces: None,
            })
        };
        Ok(Details {
            task: Some(task),
            step: format!("Ready since {at}."),
            why: format!(
                "What it does is told in its author's words. Every review it needs approved it. Its checks: {checks}.{against} {pr}{told}"
            ),
            act: vec!["Press the button.".to_owned()],
            because: "Nothing else is missing for the merge, and nobody had put it on hold by then.".to_owned(),
            choices: vec![
                choice("yes", shown.does().unwrap_or("It merges."))?,
                choice("no", "It isn't merged and stays as it is. Tell us what to change.")?,
            ],
            takes: "one press".to_owned(),
            by: None,
            undo: "We can undo it with another pull request. What it did until then can't be undone.".to_owned(),
            holds: Vec::new(),
            his: Some(His::Act(why)),
        })
    }
}
