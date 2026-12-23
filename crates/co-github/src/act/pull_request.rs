//! A merge and an approval of a pull request: what GitHub shows of each, and how an account does it.

use co_core::{PullRequestRef, Sha};
use serde::Serialize;

use crate::act::{Act, ActError, Before, OnGitHub, Stood};
use crate::github::error::GitHubError;
use crate::github::gh::Sign;
use crate::github::rest::Pulled;
use crate::{Gh, GitHub, MergeMethod, ReviewState};

/// An act on a pull request.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OnPull<'a> {
    pr: &'a PullRequestRef,
    head: &'a Sha,
    /// How it merges; none for an approval.
    merges: Option<MergeMethod>,
}

impl<'a> OnPull<'a> {
    /// `act`, where it is one on a pull request and one alone.
    pub(crate) fn of(act: &'a Act) -> Option<OnPull<'a>> {
        match act {
            Act::Merge {
                pr,
                head,
                how,
                approves: false,
            } => Some(OnPull {
                pr,
                head,
                merges: Some(*how),
            }),
            Act::Approve { pr, head } => Some(OnPull { pr, head, merges: None }),
            _ => None,
        }
    }

    /// Why the act can't be done on `pull` now.
    fn stops(self, pull: &Pulled, before: &Before) -> Option<String> {
        let base = before.base.as_deref().filter(|base| *base != pull.base.name);
        match pull {
            _ if pull.merged => Some("it is merged already".into()),
            _ if pull.state != "open" => Some("it is closed".into()),
            _ if pull.head.sha != *self.head => Some(format!("its newest commit is {} now", pull.head.sha)),
            _ => base.map(|base| format!("it goes into {} now, not into {base}", pull.base.name)),
        }
    }
}

impl OnGitHub for OnPull<'_> {
    fn before(&self, github: &Gh, before: Before) -> Result<Before, ActError> {
        let pull = github.pulled(self.pr)?;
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

    fn stood(&self, github: &Gh, before: &Before, _: Option<&str>) -> Result<Stood, GitHubError> {
        let pull = github.pulled(self.pr)?;
        if self.merges.is_none() {
            let reviews = github.reviews(self.pr)?;
            let given = reviews.into_iter().find(|review| {
                before.newest.is_none_or(|newest| review.id > newest)
                    && review.state == ReviewState::Approved
                    && review.commit == self.head.as_str()
                    && before.names(&review.author)
            });
            if let Some(review) = given {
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
            let base = before.base.as_deref().is_none_or(|base| base == pull.base.name);
            return Ok(if pull.head.sha == *self.head && base && before.names(&by) {
                Stood::Done {
                    link: self.pr.to_string(),
                    by: Some(by),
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

    fn send(&self, github: &Gh, sign: Sign<'_>) -> Result<Option<String>, GitHubError> {
        let (route, sha) = (format!("repos/{}/pulls/{}", self.pr.repo, self.pr.number), self.head);
        match self.merges {
            Some(how) => {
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
        .map(|_| None)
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
