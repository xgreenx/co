//! A PR as GitHub has it while a record on it is written: its head with the review groups, base and files there, or
//! its commits for a record at another one.

use std::{
    collections::BTreeSet,
    path::Path,
};

use co_core::{
    ChangeName,
    ChangeOpened,
    Config,
    Decision,
    GateName,
    Group,
    PrSettled,
    PrState,
    PullRequestRef,
    Refusal,
    Refuses,
    Sha,
    ShortSha as _,
    Subject,
};
use co_github::{
    GitHub,
    GitHubError,
    PullRequest,
};
use co_store::task::{
    Approvals,
    Judge,
    Task,
};

use crate::{
    change::Checkout,
    company::CompanyError,
};

/// A PR as GitHub has it while a record on it is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Live {
    /// Its head.
    pub head: Sha,
    /// The branch it goes into; none for a change that no pull request shows.
    pub base: Option<String>,
    /// Open, merged or closed, read with the head.
    pub state: PrState,
    /// Whether its author has yet to mark it ready.
    pub draft: bool,
    /// What the record is held against.
    pub read: Read,
}

/// What a record on a PR is held against, by the commit it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Read {
    /// The PR at its head, which the record names.
    Head(AtHead),
    /// The PR's commits, for a record at another one than the head.
    Commits(BTreeSet<Sha>),
    /// Why the files it changes do not read at its head, which the record names, though GitHub answered.
    Unlisted(String),
}

/// A PR at its head.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtHead {
    /// The review groups it requires, by its paths and the gate's own; the turn adds the team lead's tags standing
    /// when it is read.
    pub required: Vec<Group>,
    /// The commit of the base branch GitHub last compared the PR with, which can lag behind the tip; none where GitHub
    /// does not say it.
    pub base_sha: Option<Sha>,
    /// Every path it changes.
    pub files: Vec<String>,
}

/// Why a verdict is refused whose reviewer has something to read first.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{why}")]
pub struct ReadFirst {
    /// The refusal, which names what that is.
    pub(crate) why: Refusal,
    /// The commit from which on the change is unread; none where all of it is to be read again.
    pub since: Option<Sha>,
}

impl Refuses for ReadFirst {}

/// What a [`Live`] is read from.
pub struct Reads<'a, G> {
    /// What answers for the PR.
    pub github: &'a G,
    /// The build's config, whose tables name the seats.
    pub config: &'a Config,
    /// What the company's reviews say of a merged request, for a pinned line's move.
    pub approvals: &'a dyn Approvals,
}

impl Live {
    /// The PR as `reads` has it for a record at `sha`, else at its head: its commits when `sha` names another one;
    /// none when GitHub does not answer.
    pub fn read(
        reads: &Reads<'_, impl GitHub>,
        pr: &PullRequestRef,
        sha: Option<&Sha>,
    ) -> Option<Live> {
        let Reads { github, config, .. } = *reads;
        let url = pr.to_string();
        let read = || {
            let got = github.pull_request(Some(&url), None, Path::new("."))?;
            let draft = got.unready();
            let read = if sha.is_some_and(|sha| *sha != got.head_sha) {
                Read::Commits(github.pr_commits(pr)?.into_iter().collect())
            } else {
                let listed = github
                    .changed_files(&got)
                    .and_then(|files| Ok((reads.pinned(&got, &files)?, files)));
                match listed {
                    Ok((pinned, files)) => Read::Head(AtHead {
                        required: pinned.unwrap_or_else(|| {
                            config.required(&pr.repo, &files, GateName::Merge, &[])
                        }),
                        base_sha: got.base_sha,
                        files,
                    }),
                    Err(error) if error.answered() => Read::Unlisted(error.to_string()),
                    Err(error) => return Err(error),
                }
            };
            Ok(Live {
                head: got.head_sha,
                base: Some(got.base),
                state: got.state,
                draft,
                read,
            })
        };
        read()
            .inspect_err(|error: &GitHubError| {
                tracing::warn!(pr = %url, %error, "co_review::live::Live::read: GitHub did not answer");
            })
            .ok()
    }
}

impl<G: GitHub> Reads<'_, G> {
    /// The groups that `pr` needs in place of all others where `files` is one file whose pinned line alone moves.
    fn pinned(
        &self,
        pr: &PullRequest,
        files: &[String],
    ) -> Result<Option<Vec<Group>>, GitHubError> {
        let Reads {
            github,
            config,
            approvals,
        } = *self;
        let table = &config.approvals.merge;
        let repo = &pr.reference.repo;
        let ([path], Some(base)) = (files, &pr.base_sha) else {
            return Ok(None);
        };
        if !table
            .pins
            .iter()
            .any(|pin| pin.repo == *repo && pin.path == *path)
        {
            return Ok(None);
        }
        // By its two commits: the PR's own list may be of a later head.
        let change = github.compare(repo, base.as_str(), pr.head_sha.as_str())?;
        Ok(Judge { table, github }
            .pin(repo, &change.files, approvals)?
            .groups())
    }
}

impl Live {
    /// Its head, and its base where that is known.
    pub fn commits(&self) -> Vec<&Sha> {
        [&self.head].into_iter().chain(self.base_sha()).collect()
    }

    /// The commit of its base branch GitHub last compared it with, where that is known.
    pub fn base_sha(&self) -> Option<&Sha> {
        match &self.read {
            Read::Head(head) => head.base_sha.as_ref(),
            Read::Commits(_) | Read::Unlisted(_) => None,
        }
    }

    /// The change `opened` of `task`, which no pull request shows, for a record at `sha`: its head and groups by its own
    /// record, its files by `clone`.
    pub fn opened(
        task: &Task,
        opened: &ChangeOpened,
        sha: &Sha,
        clone: &Checkout,
    ) -> Live {
        let subject = Subject::Change(opened.change);
        let read = match *sha == opened.head {
            false => Read::Commits(BTreeSet::new()),
            true => match clone.files(opened.base.as_str(), opened.head.as_str()) {
                Ok(files) => Read::Head(AtHead {
                    required: task.required_at(
                        &subject,
                        &task.thread(&subject),
                        Some(&opened.head),
                    ),
                    base_sha: Some(opened.base.clone()),
                    files: files.lines().map(str::to_owned).collect(),
                }),
                Err(error) => Read::Unlisted(error.to_string()),
            },
        };
        Live {
            head: opened.head.clone(),
            base: None,
            state: PrState::Open,
            draft: false,
            read,
        }
    }

    /// The PR at its head, for a record at `sha`; none when that is another commit, or when its files do not read.
    pub fn at(&self, sha: &Sha) -> Option<&AtHead> {
        match &self.read {
            Read::Head(head) if self.head == *sha => Some(head),
            Read::Head(_) | Read::Commits(_) | Read::Unlisted(_) => None,
        }
    }

    /// Why the files that the PR changes at `sha`, its head, do not read.
    fn unlisted(&self, sha: &Sha) -> Option<&str> {
        match &self.read {
            Read::Unlisted(why) if self.head == *sha => Some(why),
            Read::Head(_) | Read::Commits(_) | Read::Unlisted(_) => None,
        }
    }

    /// The settle `task` lacks for `pr`: GitHub reports it merged or closed, and the task records it open
    /// or settled otherwise.
    pub(crate) fn unrecorded_settle(
        &self,
        task: &Task,
        pr: &PullRequestRef,
    ) -> Option<PrSettled> {
        let recorded = task.settled.get(pr).map(|settled| settled.body.state);
        (self.state != PrState::Open && recorded != Some(self.state)).then(|| PrSettled {
            url: pr.clone().into(),
            state: self.state,
        })
    }
}

/// A record about to be written on a change, with what GitHub answers for its pull request, none where it did not
/// answer, or for one without a pull request what the store and git do.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OnPr<'a> {
    /// The change.
    pub change: &'a ChangeName,
    /// The answer.
    pub live: Option<&'a Live>,
}

impl<'a> OnPr<'a> {
    /// The PR as GitHub has it, when the record names its live head; refused for an approve or a typed review of any
    /// other commit, or when GitHub did not answer or gave no list of its files that holds.
    pub(crate) fn at_head(
        &self,
        sha: &Sha,
        decision: Decision,
    ) -> Result<&'a AtHead, CompanyError> {
        let Some(live) = self.live else {
            return Err(Refusal::new(format!(
                "GitHub did not answer, so the live head of {} is unknown: the {decision} is not recorded. Run it \
                 again once GitHub answers.",
                self.change
            ))
            .into());
        };
        if let Some(why) = live.unlisted(sha) {
            return Err(Refusal::new(format!(
                "the {decision} is not recorded: {} is at {sha}, but the files it changes do not read: {why}",
                self.change
            ))
            .into());
        }
        live.at(sha).ok_or_else(|| {
            let noun = match decision {
                Decision::Approve => "an approve",
                Decision::Changes => "a changes",
            };
            let why = Refusal::new(format!(
                "{} is at {}, so {noun} at {sha} is not recorded: read {}..{} first, then {decision} with --sha {}",
                self.change,
                live.head,
                sha.short_sha(),
                live.head.short_sha(),
                live.head
            ));
            let since = Some(sha.clone());
            ReadFirst { why, since }.into()
        })
    }

    /// The review groups a record at `sha` carries: those of the live head, none at another commit, which must be
    /// one of the PR's or one its thread holds an entry at (`in_thread`).
    pub(crate) fn groups(
        &self,
        sha: &Sha,
        in_thread: bool,
    ) -> Result<Vec<Group>, Refusal> {
        if let Some(head) = self.live.and_then(|live| live.at(sha)) {
            return Ok(head.required.clone());
        }
        let listed = |live: &Live| matches!(&live.read, Read::Commits(commits) if commits.contains(sha));
        if in_thread || self.live.is_some_and(listed) {
            return Ok(Vec::new());
        }
        let why = match self.live {
            None => "GitHub did not answer, and".to_owned(),
            Some(live) => match live.unlisted(sha) {
                Some(why) => format!(
                    "the files that {} changes do not read: {why}; and",
                    self.change
                ),
                None => format!(
                    "it is no commit of {}, which is at {}, and",
                    self.change, live.head
                ),
            },
        };
        Err(Refusal::new(format!(
            "nothing is recorded at {sha}: {why} the PR's thread holds no entry there."
        )))
    }

    /// The base tip a verdict at `sha` was given on: GitHub's answer when `sha` is the live head, none for another
    /// commit, whose base it does not say.
    pub(crate) fn base_at(&self, sha: &Sha) -> Option<&Sha> {
        self.live?.at(sha)?.base_sha.as_ref()
    }
}
