//! A merge and an approval of a pull request: what GitHub shows of each, and how an account does it.

use std::{
    collections::BTreeSet,
    slice,
};

use co_core::{
    PrState,
    PullRequestRef,
    Sha,
};
use serde::Serialize;

use crate::{
    AskAgain,
    Gh,
    GitHub,
    GitHubReview,
    MergeMethod,
    RequiredChecks,
    ReviewState,
    act::{
        Act,
        ActError,
        Before,
        HeldBack,
        OnGitHub,
        Prepared,
        Ready,
        Stood,
        WaitsOn,
    },
    github::{
        company_approval::CompanyApproval,
        error::GitHubError,
        gh::Sign,
        rest::{
            MergeableState,
            Pulled,
        },
    },
};

/// What marks a draft ready for review: REST has no call for it.
const MARK_READY: &str = include_str!("../../graphql/mark_ready.graphql");

/// Why an approval from the owner's account is dismissed.
pub(crate) const UNMERGED: &str = "The merge that it was given for did not go through.";
/// Why the App's is.
const REVIEWED_AGAIN: &str = "This pull request is under review again.";

/// An act on a pull request.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OnPull<'a> {
    pr: &'a PullRequestRef,
    head: &'a Sha,
    /// How it merges, and the branch it goes into as the owner read it; none for an approval.
    merges: Option<(MergeMethod, &'a str)>,
}

impl Pulled {
    /// Why GitHub's own button wouldn't merge it now. The call that merges doesn't ask: from an account that no rule of
    /// the branch binds, it merges all the same, which the owner's own press means. Of a draft GitHub tells the rest once
    /// it is marked ready.
    fn held(&self, before: &Before) -> Option<String> {
        let into = &self.base.name;
        Some(match &self.mergeable_state {
            state if self.draft && *state != MergeableState::Dirty => return None,
            MergeableState::Clean
            | MergeableState::HasHooks
            | MergeableState::Unstable => return None,
            MergeableState::Blocked | MergeableState::Behind if before.passes_rules() => {
                return None
            }
            MergeableState::Blocked => {
                "GitHub's rules hold it back: a check or an approval may be missing"
                    .into()
            }
            MergeableState::Behind => format!("it has to be updated with {into} first"),
            MergeableState::Dirty => format!("it conflicts with {into}"),
            MergeableState::Unknown => {
                "GitHub hasn't worked out yet whether it can merge".into()
            }
            MergeableState::Other(other) => format!("GitHub calls its merge {other:?}"),
        })
    }
}

impl<'a> OnPull<'a> {
    /// `act`, where it is one on a pull request and one alone.
    pub(crate) fn of(act: &'a Act) -> Option<OnPull<'a>> {
        match act {
            Act::Merge {
                pr,
                head,
                base,
                how,
                approves: false,
            } => Some(OnPull {
                pr,
                head,
                merges: Some((*how, base)),
            }),
            Act::Approve { pr, head } => Some(OnPull {
                pr,
                head,
                merges: None,
            }),
            _ => None,
        }
    }

    /// What holds this merge of `pull` back for a time only, and how GitHub tells it: a press of the owner's waits for that.
    fn passes(self, pull: &Pulled, before: &Before) -> Option<HeldBack> {
        let base = self.goes_into(before);
        let same =
            pull.head.sha == *self.head && base.is_none_or(|base| base == pull.base.name);
        if self.merges.is_none()
            || !self.may_wait(before)
            || pull.merged
            || pull.state != PrState::Open
            || !same
        {
            return None;
        }
        let into = &pull.base.name;
        let (on, why) = match &pull.mergeable_state {
            MergeableState::Dirty => {
                (WaitsOn::Conflict, format!("it conflicts with {into}"))
            }
            MergeableState::Blocked => (
                WaitsOn::Rule,
                format!("GitHub refuses it while a rule of {into} isn't met"),
            ),
            MergeableState::Behind => (
                WaitsOn::Rule,
                format!("GitHub refuses it while it is behind {into}"),
            ),
            MergeableState::Unknown => (
                WaitsOn::Github,
                "GitHub hasn't worked out yet whether it can merge".into(),
            ),
            MergeableState::Clean
            | MergeableState::HasHooks
            | MergeableState::Unstable
            | MergeableState::Other(_) => {
                return None;
            }
        };
        Some(HeldBack {
            on,
            why,
            rules: None,
        })
    }

    /// The branch that the pull request has to go into: the one a merge names, and for an approval the one it went into
    /// at the look `before` the start.
    fn goes_into(self, before: &'a Before) -> Option<&'a str> {
        self.merges.map(|(_, base)| base).or(before.base.as_deref())
    }

    /// Why it isn't done where the pull request goes `into` a branch now: it had to go into another.
    fn turned(self, into: &str, before: &Before) -> Option<String> {
        let base = self.goes_into(before).filter(|base| *base != into)?;
        Some(format!(
            "it now merges into {into}, and you were asked about {base}"
        ))
    }

    /// Why the act can't be done on `pull` now, for what stood there `before`. An account marks a draft ready before it
    /// merges it, where it was one at that look; a program of the company's own does not.
    fn stops(self, pull: &Pulled, before: &Before) -> Option<String> {
        match pull {
            _ if pull.merged => Some("it is merged already".into()),
            _ if pull.state != PrState::Open => Some("it is closed".into()),
            _ if pull.head.sha != *self.head => {
                Some(format!("its newest commit is {} now", pull.head.sha))
            }
            _ => match self.turned(&pull.base.name, before) {
                Some(why) => Some(why),
                None if self.merges.is_none() => None,
                None if before.program && pull.draft => Some("it is a draft".into()),
                None if pull.draft && !before.draft => {
                    Some("it was made a draft since".into())
                }
                None => pull.held(before),
            },
        }
    }
}

/// Whether `line` is one of the lines that end a commit's message, such as `Signed-off-by: A Name <mail>`.
fn trails(line: &str) -> bool {
    let key = line.split_once(": ").map(|(key, _)| key);
    key.is_some_and(|key| {
        !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    })
}

impl OnPull<'_> {
    /// `pull` can be sent, unless it goes into another branch by now: GitHub's call that merges takes the commit and no
    /// branch, so each last read before it is compared. GitHub makes who opened a request the author of its squash and
    /// writes the sign-offs of its commits alone, so that the App's own is added where it opened the request and none
    /// stands.
    fn goes(
        self,
        github: &Gh,
        pull: &Pulled,
        before: &Before,
    ) -> Result<Prepared, GitHubError> {
        if let Some(why) = self.turned(&pull.base.name, before) {
            return Ok(Prepared::Stopped(why));
        }
        let squashes = self
            .merges
            .is_some_and(|(how, _)| how == MergeMethod::Squash);
        let Some(sign_off) = pull.app_sign_off().filter(|_| squashes) else {
            return Ok(Prepared::Goes { text: None });
        };
        let squash = github.squash(pull)?;
        if let Some(why) = self.turned(&squash.into, before) {
            return Ok(Prepared::Stopped(why));
        }
        let text = squash.body;
        if text
            .lines()
            .any(|line| line.eq_ignore_ascii_case(&sign_off))
        {
            return Ok(Prepared::Goes { text: None });
        }
        let text = text.trim_end();
        let between = match text.lines().next_back() {
            None => "",
            Some(last) if trails(last) => "\n",
            Some(_) => "\n\n",
        };
        Ok(Prepared::Goes {
            text: Some(format!("{text}{between}{sign_off}")),
        })
    }
}

/// The company's approvals on a pull request.
pub(crate) trait Approvals {
    /// GitHub's number of each approval that the company gave from the owner's account and that stands, with its commit.
    fn by_company(&self, github: &Gh) -> Result<Vec<(u64, Sha)>, GitHubError>;

    /// Dismisses the approval `id` on the account of `sign`, and says `why` there.
    fn dismiss(
        &self,
        github: &Gh,
        id: u64,
        why: &'static str,
        sign: Sign<'_>,
    ) -> Result<(), GitHubError>;
}

impl Approvals for PullRequestRef {
    fn by_company(&self, github: &Gh) -> Result<Vec<(u64, Sha)>, GitHubError> {
        let reviews = github.reviews(self)?;
        let ours = |review: &GitHubReview| Some((review.id, review.by_company()?));
        Ok(reviews.iter().filter_map(ours).collect())
    }

    fn dismiss(
        &self,
        github: &Gh,
        id: u64,
        why: &'static str,
        sign: Sign<'_>,
    ) -> Result<(), GitHubError> {
        let taken = Dismissing {
            message: why,
            event: "DISMISS",
        };
        let route = format!(
            "repos/{}/pulls/{}/reviews/{id}/dismissals",
            self.repo, self.number
        );
        github.write("PUT", &route, &taken, sign)?;
        Ok(())
    }
}

impl OnPull<'_> {
    /// The approval that its start gave since the look `before` it.
    fn given(
        self,
        github: &Gh,
        before: &Before,
    ) -> Result<Option<GitHubReview>, GitHubError> {
        Ok(github.reviews(self.pr)?.into_iter().find(|review| {
            before.newest.is_none_or(|newest| review.id > newest)
                && review.state == ReviewState::Approved
                && review.commit.as_ref() == Some(self.head)
                && before.names(&review.author)
        }))
    }

    /// Takes back the company's approval of this very commit on the account of `sign`, never one that the owner gave.
    pub(crate) fn withdraw(self, github: &Gh, sign: Sign<'_>) -> Result<(), ActError> {
        // None stands where a push dismissed it, as a branch can be set to.
        let given = self
            .pr
            .by_company(github)?
            .into_iter()
            .find(|(_, head)| head == self.head);
        if let Some((id, _)) = given {
            self.pr.dismiss(github, id, UNMERGED, sign)?;
        }
        Ok(())
    }

    /// Takes back those of the App's `approvals` that still stand, on the account of `sign`, while the pull request is
    /// open at this commit; whether it is.
    pub(crate) fn retract(
        self,
        github: &Gh,
        approvals: &BTreeSet<u64>,
        sign: Sign<'_>,
    ) -> Result<bool, ActError> {
        let reviews = github.reviews(self.pr)?;
        let pull = github.pulled(self.pr)?;
        if pull.state != PrState::Open || pull.head.sha != *self.head {
            return Ok(false);
        }
        for review in reviews {
            if review.approved_by_app() && approvals.contains(&review.id) {
                self.pr.dismiss(github, review.id, REVIEWED_AGAIN, sign)?;
            }
        }
        Ok(true)
    }

    /// Reads the open pull request `again` while `goes_on` holds for it.
    fn settle(
        self,
        github: &Gh,
        again: AskAgain,
        pull: &mut Pulled,
        goes_on: impl Fn(&Pulled) -> bool,
    ) {
        let goes_on = |pull: &Pulled| pull.state == PrState::Open && goes_on(pull);
        if goes_on(pull) {
            again.until(|| {
                github.pulled(self.pr).is_ok_and(|now| {
                    *pull = now;
                    !goes_on(pull)
                })
            });
        }
    }
}

impl OnGitHub for OnPull<'_> {
    /// A merge that GitHub still works out, as right after an approval, is asked for `again`. What a press of the owner's
    /// waits for stops nothing here, and neither does a GitHub that gives no answer.
    fn before(
        &self,
        github: &Gh,
        again: AskAgain,
        before: Before,
    ) -> Result<Before, ActError> {
        let mut pull = match github.pulled(self.pr) {
            Err(e) if self.may_wait(&before) && !e.hidden() => return Ok(before),
            pull => pull?,
        };
        if self.merges.is_some() {
            self.settle(github, again, &mut pull, |pull| {
                !pull.draft && pull.mergeable_state == MergeableState::Unknown
            });
        }
        let newest = match self.merges {
            Some(_) => None,
            None => match github.reviews(self.pr) {
                Err(e) if self.may_wait(&before) && !e.hidden() => return Ok(before),
                reviews => reviews?.iter().map(|review| review.id).max(),
            },
        };
        let before = Before {
            newest,
            base: Some(pull.base.name.clone()),
            draft: pull.draft,
            ..before
        };
        match self.stops(&pull, &before) {
            Some(why) if self.passes(&pull, &before).is_none() => {
                Err(ActError::Stands(why))
            }
            Some(_) | None => Ok(before),
        }
    }

    fn stood(
        &self,
        github: &Gh,
        before: &Before,
        _: Option<&str>,
    ) -> Result<Stood, GitHubError> {
        let pull = github.pulled(self.pr)?;
        if self.merges.is_none() {
            if let Some(review) = self.given(github, before)? {
                return Ok(Stood::Done {
                    link: format!("{}#pullrequestreview-{}", self.pr, review.id),
                    by: Some(review.author),
                });
            }
        } else if pull.merged {
            let by = pull
                .merged_by
                .as_ref()
                .map(|by| by.login.to_string())
                .unwrap_or_default();
            let base = self
                .goes_into(before)
                .is_none_or(|base| base == pull.base.name);
            return Ok(
                if pull.head.sha == *self.head && base && before.is_ours(&by) {
                    Stood::Done {
                        link: self.pr.to_string(),
                        by: Some(by),
                    }
                } else {
                    Stood::Never(format!(
                        "{by} merged it otherwise: {} into {}",
                        pull.head.sha, pull.base.name
                    ))
                },
            );
        }
        Ok(match self.stops(&pull, before) {
            Some(why) if pull.merged || pull.state != PrState::Open => Stood::Never(why),
            why => Stood::Waits(why),
        })
    }

    /// Marks a draft ready, since GitHub merges none, and reads it again: what holds it back shows only then.
    fn prepare(
        &self,
        github: &Gh,
        again: AskAgain,
        sign: Sign<'_>,
        before: &Before,
    ) -> Result<Prepared, GitHubError> {
        if self.merges.is_none() {
            return Ok(Prepared::Goes { text: None });
        }
        let mut pull = github.pulled(self.pr)?;
        if !pull.draft {
            return self.goes(github, &pull, before);
        }
        if !before.draft {
            return match self.stops(&pull, before) {
                Some(why) => Ok(Prepared::Stopped(why)),
                None => self.goes(github, &pull, before),
            };
        }
        let ready = MarkedReady {
            query: MARK_READY,
            variables: ReadyOf { id: &pull.node_id },
        };
        github.write("POST", "graphql", &ready, sign)?;
        self.settle(github, again, &mut pull, |pull| {
            pull.draft || pull.mergeable_state == MergeableState::Unknown
        });
        let still = pull.draft.then(|| "GitHub still shows a draft".to_owned());
        let why = still.or_else(|| self.stops(&pull, before));
        match why {
            Some(why) => Ok(Prepared::Stopped(format!("it was marked ready, and {why}"))),
            None => self.goes(github, &pull, before),
        }
    }

    fn may_wait(&self, before: &Before) -> bool {
        before.passes_rules()
    }

    fn waits(&self, github: &Gh, before: &Before) -> Option<HeldBack> {
        match github.pulled(self.pr) {
            Ok(pull) => self.passes(&pull, before),
            Err(e) if self.may_wait(before) && !e.hidden() => Some(HeldBack {
                on: WaitsOn::Github,
                why: format!("GitHub gave no answer: {e}"),
                rules: None,
            }),
            Err(_) => None,
        }
    }

    fn unpassed(
        &self,
        github: &Gh,
        before: &Before,
    ) -> Result<Option<String>, GitHubError> {
        if self.merges.is_none() || before.pressed {
            return Ok(None);
        }
        let read = github
            .checks_now(slice::from_ref(self.pr))?
            .whole()?
            .remove(self.pr);
        let Some(ci) = read else {
            return Ok(Some("GitHub doesn't show how its checks stand".into()));
        };
        if ci.head != *self.head {
            return Ok(Some(format!("its newest commit is {} now", ci.head)));
        }
        let lacks = (!ci.required.is_empty()).then(|| ci.required_checks());
        let lacks = lacks.filter(|checks| *checks != RequiredChecks::Passed);
        Ok(lacks.map(|checks| {
            let (into, all) = (&ci.base, ci.required.join(", "));
            format!("{into} requires {all}, and at this commit its checks are {checks}")
        }))
    }

    fn ruled(&self) -> Option<&PullRequestRef> {
        Some(self.pr)
    }

    fn send(
        &self,
        github: &Gh,
        _: AskAgain,
        sign: Sign<'_>,
        ready: Ready<'_>,
    ) -> Result<Option<String>, GitHubError> {
        let (route, sha) = (
            format!("repos/{}/pulls/{}", self.pr.repo, self.pr.number),
            self.head,
        );
        match self.merges {
            Some((how, _)) => github.write(
                "PUT",
                &format!("{route}/merge"),
                &Merging {
                    sha,
                    merge_method: how,
                    commit_message: ready.text,
                },
                sign,
            ),
            None => {
                let review = Reviewing {
                    commit_id: sha,
                    event: "APPROVE",
                    body: ready
                        .before
                        .by_agent()
                        .then(|| CompanyApproval(sha.clone()).to_string()),
                };
                github.write("POST", &format!("{route}/reviews"), &review, sign)
            }
        }
        .map(|_| None)
    }
}

/// The body that marks a draft ready for review.
#[derive(Serialize)]
struct MarkedReady<'a> {
    query: &'static str,
    variables: ReadyOf<'a>,
}

/// The pull request that [`MARK_READY`] takes.
#[derive(Serialize)]
struct ReadyOf<'a> {
    id: &'a str,
}

/// The body that merges a pull request. GitHub refuses it once the head is another one.
#[derive(Serialize)]
struct Merging<'a> {
    sha: &'a Sha,
    merge_method: MergeMethod,
    /// What stands below the commit's title; GitHub's own text where it is left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    commit_message: Option<String>,
}

/// The body that approves a pull request.
#[derive(Serialize)]
struct Reviewing<'a> {
    commit_id: &'a Sha,
    event: &'static str,
    /// Who gave it, where the owner didn't.
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<String>,
}

/// The body that takes an approval back.
#[derive(Serialize)]
struct Dismissing {
    message: &'static str,
    event: &'static str,
}
