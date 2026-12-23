//! A merge and an approval of a pull request: what GitHub shows of each, and how an account does it.

use co_core::{PullRequestRef, Sha};
use serde::Serialize;

use crate::act::{Act, ActError, Before, Stood};
use crate::github::error::GitHubError;
use crate::github::gh::Sign;
use crate::github::rest::Pulled;
use crate::{AskAgain, Gh, GitHub, Login, MergeMethod, ReviewState};

/// What GitHub says of a merge while it works out whether it can.
const UNKNOWN: &str = "unknown";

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
    /// the branch binds, it merges all the same.
    fn held(&self) -> Option<String> {
        let into = &self.base.name;
        Some(match self.mergeable_state.as_str() {
            // A failing check that no rule asks for leaves it `unstable`.
            "clean" | "has_hooks" | "unstable" => return None,
            "blocked" => format!("a rule of {into} holds it back, such as a check or an approval that it lacks"),
            "behind" => format!("it is behind {into}, and a rule asks for the newest"),
            "dirty" => format!("it conflicts with {into}"),
            "draft" => "it is a draft".into(),
            UNKNOWN => "GitHub hasn't worked out yet whether it can merge".into(),
            other => format!("GitHub calls its merge {other:?}"),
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
            Act::Approve { pr, head } => Some(OnPull { pr, head, merges: None }),
            _ => None,
        }
    }

    /// Fills into `before` what stands there; an error where the act can't be done on it. A merge that GitHub still
    /// works out, as right after an approval, is asked for `again`.
    pub(crate) fn before(self, github: &Gh, again: AskAgain, before: Before) -> Result<Before, ActError> {
        let mut pull = github.pulled(self.pr)?;
        let unknown = |pull: &Pulled| pull.state == "open" && pull.mergeable_state == UNKNOWN;
        if self.merges.is_some() && unknown(&pull) {
            again.until(|| {
                github.pulled(self.pr).is_ok_and(|now| {
                    pull = now;
                    !unknown(&pull)
                })
            });
        }
        let newest = match self.merges {
            Some(_) => None,
            None => github.reviews(self.pr)?.iter().map(|review| review.id).max(),
        };
        let before = Before {
            newest,
            base: Some(pull.base.name.clone()),
            ..before
        };
        match self.stops(&pull, &before) {
            Some(why) => Err(ActError::Stands(why)),
            None => Ok(before),
        }
    }

    /// The branch that the pull request has to go into: the one a merge names, and for an approval the one it went into
    /// at the look `before` the start.
    fn goes_into(self, before: &'a Before) -> Option<&'a str> {
        self.merges.map(|(_, base)| base).or(before.base.as_deref())
    }

    /// Why the act can't be done on `pull` now.
    fn stops(self, pull: &Pulled, before: &Before) -> Option<String> {
        let into = &pull.base.name;
        match pull {
            _ if pull.merged => Some("it is merged already".into()),
            _ if pull.state != "open" => Some("it is closed".into()),
            _ if pull.head.sha != *self.head => Some(format!("its newest commit is {} now", pull.head.sha)),
            _ => match self.goes_into(before).filter(|base| *base != into) {
                Some(base) => Some(format!("it goes into {into} now, not into {base}")),
                None => self.merges.and_then(|_| pull.held()),
            },
        }
    }

    /// What GitHub shows of the act since `before`.
    pub(crate) fn stood(self, github: &Gh, before: &Before) -> Result<Stood, GitHubError> {
        let ours = |login: &str| {
            before
                .by
                .as_deref()
                .is_none_or(|by| Login::from(by) == Login::from(login))
        };
        let pull = github.pulled(self.pr)?;
        if self.merges.is_none() {
            let reviews = github.reviews(self.pr)?;
            let given = reviews.into_iter().find(|review| {
                before.newest.is_none_or(|newest| review.id > newest)
                    && review.state == ReviewState::Approved
                    && review.commit == self.head.as_str()
                    && ours(&review.author)
            });
            if let Some(review) = given {
                return Ok(Stood::Done {
                    link: format!("{}#pullrequestreview-{}", self.pr, review.id),
                    by: review.author,
                });
            }
        } else if pull.merged {
            let by = pull
                .merged_by
                .as_ref()
                .map(|by| by.login.to_string())
                .unwrap_or_default();
            let base = self.goes_into(before).is_none_or(|base| base == pull.base.name);
            return Ok(if pull.head.sha == *self.head && base && ours(&by) {
                Stood::Done {
                    link: self.pr.to_string(),
                    by,
                }
            } else {
                Stood::Never(format!(
                    "it was merged otherwise: {} into {} by {by}",
                    pull.head.sha, pull.base.name
                ))
            });
        }
        Ok(match self.stops(&pull, before) {
            Some(why) if pull.merged || pull.state != "open" => Stood::Never(why),
            why => Stood::Waits(why),
        })
    }

    /// Asks GitHub to do it, on the account of `sign`.
    pub(crate) fn send(self, github: &Gh, sign: Sign<'_>) -> Result<(), GitHubError> {
        let (route, sha) = (format!("repos/{}/pulls/{}", self.pr.repo, self.pr.number), self.head);
        match self.merges {
            Some((how, _)) => {
                let merge_method = match how {
                    MergeMethod::Rebase => "rebase",
                    MergeMethod::Merge => "merge",
                    MergeMethod::Squash => "squash",
                };
                github.write("PUT", &format!("{route}/merge"), &Merging { sha, merge_method }, sign)
            }
            None => {
                let review = Reviewing {
                    commit_id: sha,
                    event: "APPROVE",
                };
                github.write("POST", &format!("{route}/reviews"), &review, sign)
            }
        }
        .map(drop)
    }
}

/// The body that merges a pull request. GitHub refuses it once the head is another one.
#[derive(Serialize)]
struct Merging<'a> {
    sha: &'a Sha,
    merge_method: &'static str,
}

/// The body that approves a pull request.
#[derive(Serialize)]
struct Reviewing<'a> {
    commit_id: &'a Sha,
    event: &'static str,
}
