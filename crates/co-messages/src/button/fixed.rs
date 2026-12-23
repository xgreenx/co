//! What the owner reads of the four acts besides a merge and an approval of a pull request: a workflow's start, another
//! attempt of a run, the approval of one that waits, and a release's publication. An act that GitHub no longer shows as
//! it stands is stopped.

use std::collections::BTreeMap;
use std::iter;

use co_core::{Buttons, Doing, Meaning, Repo, RunRef, Sha};
use co_github::{ActionsRun, Asset, Gh, GitHubError, Placed, Release};

use crate::button::{Act, Shown, ShownPart};

/// Where a repository keeps its workflows.
const WORKFLOWS: &str = ".github/workflows/";
/// The four acts on `github`, told in the words of `buttons`.
pub struct Fixed<'a> {
    /// GitHub, on the login that acts.
    pub github: &'a Gh,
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

/// Why an act can't be shown.
#[derive(Debug, thiserror::Error)]
pub enum FixedError {
    /// It is a merge or an approval of a pull request.
    #[error("a merge or an approval of a pull request is not one of the four fixed acts")]
    PullRequest,
    /// The run waits for no approval of that environment, or of any.
    #[error("{0} waits for no such approval")]
    NotWaiting(RunRef),
    /// The run waits for more than one approval, and none was named.
    #[error("{run} waits for the approval of several environments, so name one: {names}")]
    Several {
        /// The run.
        run: RunRef,
        /// The environments, with commas between them.
        names: String,
    },
    /// GitHub did not answer.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
}

/// What a read of GitHub says of an act.
struct Found {
    /// What more the owner reads.
    more: Vec<ShownPart>,
    /// What it does.
    meaning: Meaning,
    /// What has it asked twice, whatever it does.
    doubts: Vec<String>,
    /// What stops it.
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

impl Fixed<'_> {
    /// The act that lets `run` go on as it waits now: for `environment`, or for the one it waits for where none is named.
    pub fn approval_of(&self, run: &RunRef, environment: Option<&str>) -> Result<Act, FixedError> {
        let mut waits = self.github.waits(run)?;
        waits.retain(|waiting| environment.is_none_or(|name| name == waiting.name));
        let names: Vec<String> = waits.into_iter().map(|waiting| waiting.name).collect();
        let [environment] = names.as_slice() else {
            return Err(match names.is_empty() {
                true => FixedError::NotWaiting(run.clone()),
                false => FixedError::Several {
                    run: run.clone(),
                    names: names.join(", "),
                },
            });
        };
        let now = self.github.run(run)?;
        Ok(Act::ApproveRun {
            run: run.clone(),
            attempt: Self::attempt(&now),
            environment: environment.clone(),
            head: now.head_sha,
        })
    }

    /// The act that runs `run` once more after the attempt it stands at now.
    pub fn rerun_of(&self, run: &RunRef) -> Result<Act, FixedError> {
        let now = self.github.run(run)?;
        Ok(Act::Rerun {
            run: run.clone(),
            attempt: Self::attempt(&now),
            head: now.head_sha,
        })
    }

    /// The attempt of `now` as an act holds it. One past what fits is no attempt of the run, so its button is stopped.
    fn attempt(now: &ActionsRun) -> u32 {
        u32::try_from(now.attempt).unwrap_or(u32::MAX)
    }

    /// `act` as the owner reads it before a press.
    pub fn look(&self, act: &Act) -> Result<Look, FixedError> {
        let Found {
            mut more,
            meaning,
            doubts,
            stops,
        } = self.found(act)?;
        if !stops.is_empty() {
            return Ok(Look::Stopped(stops));
        }
        more.extend(meaning.says().map(|says| ShownPart::new("What it does", says)));
        let asked = match &meaning {
            Meaning::Once(_) if doubts.is_empty() => None,
            Meaning::Once(says) => Some(says.as_str()),
            Meaning::Unknown | Meaning::Twice(_) => meaning.again(),
        };
        let again = asked.map(|says| {
            let whole: Vec<&str> = iter::once(says).chain(doubts.iter().map(String::as_str)).collect();
            whole.join(" ")
        });
        let shown = Shown::of(act.clone(), more, Vec::new(), again);
        Ok(Look::Ready(Box::new(shown)))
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
                let stop = match self.github.branch_head(repo, branch)? {
                    Some(now) if now == *head => None,
                    Some(now) => Some(format!("{branch} ends at {now} now, not at {head}.")),
                    None => Some(format!("There is no branch {branch} any more.")),
                };
                Ok(Found {
                    more: Vec::new(),
                    meaning: self.buttons.meaning(Doing::StartWorkflow {
                        repo,
                        workflow: &workflow.to_string(),
                        branch,
                        inputs,
                    }),
                    doubts: Vec::new(),
                    stops: stop.into_iter().collect(),
                })
            }
            Act::Rerun { run, attempt, head } => {
                let now = self.github.run(run)?;
                let origin = Origin::of(&now, &run.repo);
                let mut stops = Self::moved(&now, *attempt, head);
                if !now.completed() {
                    stops.push("The run hasn't ended yet.".to_owned());
                }
                // GitHub doesn't tell the inputs a run was started with.
                let (branch, doubts) = self.followed(&run.repo, &origin, head)?;
                let told = branch.filter(|_| !now.event.hides_inputs());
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
                    doubts,
                    stops,
                })
            }
            Act::ApproveRun {
                run,
                attempt,
                environment,
                head,
            } => {
                let now = self.github.run(run)?;
                let origin = Origin::of(&now, &run.repo);
                let mut stops = Self::moved(&now, *attempt, head);
                let waits = self.github.waits(run)?;
                match waits.iter().find(|waiting| waiting.name == *environment) {
                    None => stops.push(Self::unasked(environment)),
                    Some(waiting) if !waiting.approvable => {
                        stops.push(format!(
                            "GitHub lets another person approve {environment}, not this account."
                        ));
                    }
                    Some(_) => {}
                }
                let (branch, mut doubts) = self.followed(&run.repo, &origin, head)?;
                if now.event.hides_inputs() {
                    doubts.push("GitHub doesn't tell what the run was started with.".to_owned());
                }
                Ok(Found {
                    more: origin.facts(&now),
                    meaning: branch.map_or(Meaning::Unknown, |branch| {
                        self.buttons.meaning(Doing::ApproveRun {
                            repo: &run.repo,
                            workflow: origin.workflow,
                            branch,
                            environment,
                        })
                    }),
                    doubts,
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
                let draft = self.github.release(repo, *release)?;
                let tagged = self.github.tag_head(repo, tag)?;
                let mut stops = Self::redrafted(&draft, tag, *prerelease, text, files);
                match tagged {
                    Some(now) if now == *head => {}
                    Some(now) => stops.push(format!("The tag {tag} stands at {now}, not at {head}.")),
                    // GitHub makes the tag where the draft says, and a branch there moves on.
                    None => {
                        let target = draft.target.as_str();
                        if target != head.as_str() && self.github.branch_head(repo, target)?.as_ref() != Some(head) {
                            stops.push(format!(
                                "GitHub would make the tag {tag} at {target}, which is not {head}."
                            ));
                        }
                    }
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
                    doubts: Vec::new(),
                    stops,
                })
            }
        }
    }

    /// The branch of ours whose workflow the run of `origin` at `head` follows, and what a newer commit there has the
    /// owner asked. None for a fork's, and for a tag, whose name GitHub gives as a branch's.
    fn followed<'r>(
        &self,
        repo: &Repo,
        origin: &Origin<'r>,
        head: &Sha,
    ) -> Result<(Option<&'r str>, Vec<String>), FixedError> {
        let Some(branch) = origin.branch else {
            return Ok((None, Vec::new()));
        };
        Ok(match self.github.placed(repo, branch, head)? {
            Placed::Last => (Some(branch), Vec::new()),
            Placed::Behind(now) => {
                let doubt = format!("{branch} has moved on to {now}, and this run is of {head}.");
                (Some(branch), vec![doubt])
            }
            Placed::Elsewhere => (None, Vec::new()),
        })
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
