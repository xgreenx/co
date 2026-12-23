//! The four acts of a button besides a merge and an approval: a workflow's start, another attempt of a run, the approval
//! of one that waits, and a release's publication. Each is read from GitHub for the owner, and read again right before
//! it is done: an act that GitHub no longer shows as it stands is not done.

use std::collections::BTreeMap;

use co_core::{Buttons, Doing, Meaning, Repo, RunRef, Sha};
use co_github::{ActionsRun, Asset, GitHubError, Publication, Release, RunEvent, Runner};

use crate::button::{Act, Shown, ShownPart};

/// Where a repository keeps its workflows.
const WORKFLOWS: &str = ".github/workflows/";
/// How much of a refusal says that GitHub did nothing: any 4xx.
const REFUSED: &str = "(HTTP 4";

/// The four acts on `github`, told in the words of `buttons`.
pub struct Fixed<'a, G> {
    /// GitHub, on the login that acts.
    pub github: &'a G,
    /// What each act does.
    pub buttons: &'a Buttons,
}

/// An act as GitHub shows it now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Look {
    /// It can be done.
    Ready(Box<Shown>),
    /// It can't, one reason each.
    Stopped(Vec<String>),
}

/// Why an act was not done, or not as it was read.
#[derive(Debug, thiserror::Error)]
pub enum FixedError {
    /// It is a merge or an approval of a pull request.
    #[error("a merge or an approval of a pull request is not one of the four fixed acts")]
    PullRequest,
    /// GitHub shows it otherwise by now.
    #[error("{}", .0.join(" "))]
    Stopped(Vec<String>),
    /// GitHub did not answer a read before it.
    #[error(transparent)]
    Unread(GitHubError),
    /// GitHub did not take it, or did not answer.
    #[error(transparent)]
    Act(GitHubError),
    /// The workflow started, and nothing says on which commit.
    #[error("{run} started, and its commit could not be read: {source}")]
    Unchecked {
        /// The run.
        run: RunRef,
        /// Why.
        source: Box<GitHubError>,
    },
    /// The branch moved between the read and the start.
    #[error("{run} started on {ran} in place of {read}, so it was cancelled")]
    OtherCommit {
        /// The run.
        run: RunRef,
        /// The commit the owner read.
        read: Sha,
        /// The commit it started on.
        ran: Sha,
    },
    /// The branch moved, and the run goes on.
    #[error("{run} started on {ran} in place of {read}, and cancelling it failed: {source}")]
    NotCancelled {
        /// The run.
        run: RunRef,
        /// The commit the owner read.
        read: Sha,
        /// The commit it started on.
        ran: Sha,
        /// Why it goes on.
        source: Box<GitHubError>,
    },
}

impl FixedError {
    /// Whether the act may have been done for all that: whoever pressed looks at GitHub before pressing again.
    pub fn open(&self) -> bool {
        match self {
            FixedError::Act(GitHubError::Failed { stderr, .. }) => !stderr.contains(REFUSED),
            FixedError::Act(_)
            | FixedError::Unchecked { .. }
            | FixedError::OtherCommit { .. }
            | FixedError::NotCancelled { .. } => true,
            FixedError::PullRequest | FixedError::Stopped(_) | FixedError::Unread(_) => false,
        }
    }
}

/// What a read of GitHub says of an act: what more the owner reads, what it does, and what stops it.
struct Found {
    more: Vec<ShownPart>,
    meaning: Meaning,
    stops: Vec<String>,
}

/// Where a run comes from.
struct Origin<'r> {
    /// Its workflow's file name.
    workflow: &'r str,
    /// Its branch; none where that is another repository's.
    branch: Option<&'r str>,
}

impl<'r> Origin<'r> {
    fn of(run: &'r ActionsRun, repo: &Repo) -> Origin<'r> {
        // GitHub writes the ref behind the path of a workflow that another one calls.
        let path = run.path.split('@').next().unwrap_or_default();
        Origin {
            workflow: path.strip_prefix(WORKFLOWS).unwrap_or(path),
            branch: (run.head_repo == repo.as_str()).then_some(run.head_branch.as_str()),
        }
    }

    /// What the owner reads of it.
    fn facts(&self, run: &ActionsRun) -> Vec<ShownPart> {
        let branch = match self.branch {
            Some(branch) => branch.to_owned(),
            None => format!("{} of {}", run.head_branch, run.head_repo),
        };
        vec![
            ShownPart::new("Workflow", self.workflow),
            ShownPart::new("Branch", branch),
        ]
    }
}

impl<G: Runner> Fixed<'_, G> {
    /// `act` as the owner reads it before a press.
    pub fn look(&self, act: &Act) -> Result<Look, FixedError> {
        let Found {
            mut more,
            meaning,
            stops,
        } = self.found(act)?;
        if !stops.is_empty() {
            return Ok(Look::Stopped(stops));
        }
        let again = meaning.again().map(str::to_owned);
        if let Meaning::Once(says) = meaning {
            more.push(ShownPart::new("What it does", says));
        }
        let shown = Shown::of(act.clone(), more, Vec::new(), again);
        Ok(Look::Ready(Box::new(shown)))
    }

    /// Does `act` once, and gives the page on GitHub that shows it. A workflow that starts on another commit than the
    /// act names is cancelled.
    pub fn run(&self, act: &Act) -> Result<String, FixedError> {
        let stops = self.found(act)?.stops;
        if !stops.is_empty() {
            return Err(FixedError::Stopped(stops));
        }
        match act {
            Act::Merge { .. } | Act::Approve { .. } => Err(FixedError::PullRequest),
            Act::StartWorkflow {
                repo,
                workflow,
                branch,
                head,
                inputs,
            } => {
                let run = self
                    .github
                    .start(repo, &workflow.to_string(), branch, inputs)
                    .map_err(FixedError::Act)?;
                self.started(run, head)
            }
            Act::Rerun { run, .. } => {
                self.github.rerun(run).map_err(FixedError::Act)?;
                Ok(run.to_string())
            }
            Act::ApproveRun { run, environment, .. } => {
                let waits = self.github.waits(run).map_err(FixedError::Unread)?;
                let waiting = waits.into_iter().find(|waiting| waiting.name == *environment);
                let waiting = waiting.ok_or_else(|| FixedError::Stopped(vec![Self::unasked(environment)]))?;
                self.github.approve(run, waiting.id).map_err(FixedError::Act)?;
                Ok(run.to_string())
            }
            Act::PublishRelease {
                repo,
                release,
                tag,
                head,
                prerelease,
                text,
                ..
            } => {
                let publication = Publication {
                    tag,
                    head,
                    prerelease: *prerelease,
                    text,
                };
                self.github
                    .publish(repo, *release, &publication)
                    .map_err(FixedError::Act)
            }
        }
    }

    /// The page of `run`, which was started for the commit `read`; it is cancelled on another one.
    fn started(&self, run: RunRef, read: &Sha) -> Result<String, FixedError> {
        let ran = match self.github.run(&run) {
            Ok(now) => now.head_sha,
            Err(error) => {
                let source = Box::new(error);
                return Err(FixedError::Unchecked { run, source });
            }
        };
        if ran == *read {
            return Ok(run.to_string());
        }
        let read = read.clone();
        Err(match self.github.cancel(&run) {
            Ok(()) => FixedError::OtherCommit { run, read, ran },
            Err(error) => FixedError::NotCancelled {
                run,
                read,
                ran,
                source: Box::new(error),
            },
        })
    }

    /// What GitHub says of `act` now.
    fn found(&self, act: &Act) -> Result<Found, FixedError> {
        match act {
            Act::Merge { .. } | Act::Approve { .. } => Err(FixedError::PullRequest),
            Act::StartWorkflow {
                repo,
                workflow,
                branch,
                head,
                inputs,
            } => {
                let now = self.github.branch_head(repo, branch).map_err(FixedError::Unread)?;
                let moved = (now != *head).then(|| format!("{branch} ends at {now} now, not at {head}."));
                Ok(Found {
                    more: Vec::new(),
                    meaning: self.buttons.meaning(Doing::StartWorkflow {
                        repo,
                        workflow: &workflow.to_string(),
                        branch,
                        inputs,
                    }),
                    stops: moved.into_iter().collect(),
                })
            }
            Act::Rerun { run, attempt, head } => {
                let now = self.github.run(run).map_err(FixedError::Unread)?;
                let origin = Origin::of(&now, &run.repo);
                let mut stops = Self::moved(&now, *attempt, head);
                if !now.completed() {
                    stops.push("The run hasn't ended yet.".to_owned());
                }
                // GitHub doesn't tell the inputs a run was started with.
                let told = origin.branch.filter(|_| now.event != RunEvent::WorkflowDispatch);
                let mut more = origin.facts(&now);
                more.push(ShownPart::new("Ended as", now.state()));
                Ok(Found {
                    more,
                    meaning: told.map_or(Meaning::Unknown, |branch| {
                        self.buttons.meaning(Doing::Rerun {
                            repo: &run.repo,
                            workflow: origin.workflow,
                            branch,
                        })
                    }),
                    stops,
                })
            }
            Act::ApproveRun {
                run,
                attempt,
                environment,
                head,
            } => {
                let now = self.github.run(run).map_err(FixedError::Unread)?;
                let origin = Origin::of(&now, &run.repo);
                let mut stops = Self::moved(&now, *attempt, head);
                let waits = self.github.waits(run).map_err(FixedError::Unread)?;
                match waits.iter().find(|waiting| waiting.name == *environment) {
                    None => stops.push(Self::unasked(environment)),
                    Some(waiting) if !waiting.approvable => {
                        stops.push(format!(
                            "GitHub lets another person approve {environment}, not this account."
                        ));
                    }
                    Some(_) => {}
                }
                Ok(Found {
                    more: origin.facts(&now),
                    meaning: origin.branch.map_or(Meaning::Unknown, |branch| {
                        self.buttons.meaning(Doing::ApproveRun {
                            repo: &run.repo,
                            workflow: origin.workflow,
                            branch,
                            environment,
                        })
                    }),
                    stops,
                })
            }
            Act::PublishRelease {
                repo,
                release,
                tag,
                head,
                prerelease,
                text,
                files,
            } => {
                let draft = self.github.release(repo, *release).map_err(FixedError::Unread)?;
                let tagged = self.github.tag_head(repo, tag).map_err(FixedError::Unread)?;
                let mut stops = Self::redrafted(&draft, tag, *prerelease, text, files);
                if let Some(now) = tagged.filter(|now| now != head) {
                    stops.push(format!("The tag {tag} stands at {now}, not at {head}."));
                }
                let becomes = match prerelease {
                    true => "as a pre-release",
                    false => "as the latest release",
                };
                let says = format!(
                    "This publishes {tag} of {repo} {becomes}, for everybody who can read the repository. A workflow \
                     that waits for a release starts with it."
                );
                let title = draft.name.filter(|name| !name.is_empty());
                Ok(Found {
                    more: title.map(|title| ShownPart::new("Title", title)).into_iter().collect(),
                    meaning: Meaning::Twice(says),
                    stops,
                })
            }
        }
    }

    /// Why a run is no longer the one that was read.
    fn moved(now: &ActionsRun, attempt: u32, head: &Sha) -> Vec<String> {
        let mut stops = Vec::new();
        if now.attempt != u64::from(attempt) {
            stops.push(format!("The run is at attempt {} now, not {attempt}.", now.attempt));
        }
        if now.head_sha != *head {
            stops.push(format!("The run is of {}, not of {head}.", now.head_sha));
        }
        stops
    }

    /// Why no approval of `environment` is wanted.
    fn unasked(environment: &str) -> String {
        format!("The run doesn't wait for an approval of {environment}.")
    }

    /// Why a draft is no longer the one that was read.
    fn redrafted(
        draft: &Release,
        tag: &str,
        prerelease: bool,
        text: &str,
        files: &BTreeMap<String, String>,
    ) -> Vec<String> {
        let mut stops = Vec::new();
        if !draft.draft {
            stops.push("The release is published already.".to_owned());
        }
        if draft.tag != tag {
            stops.push(format!("The draft's tag is {} now, not {tag}.", draft.tag));
        }
        if draft.prerelease != prerelease {
            stops.push("The draft's mark as a pre-release has changed.".to_owned());
        }
        if draft.text.as_deref().unwrap_or_default() != text {
            stops.push("The draft's text has changed.".to_owned());
        }
        let same = |Asset { name, digest }: &Asset| digest.is_some() && files.get(name) == digest.as_ref();
        if draft.assets.len() != files.len() || !draft.assets.iter().all(same) {
            stops.push("The draft's files have changed, or GitHub gives no digest of one.".to_owned());
        }
        stops
    }
}
