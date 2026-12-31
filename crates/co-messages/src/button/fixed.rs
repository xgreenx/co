//! What the owner reads of the four acts besides a merge and an approval of a pull request: a workflow's start, another
//! attempt of a run, the approval of one that waits, and a release's publication. An act that GitHub no longer shows as
//! it stands is stopped.

use std::collections::BTreeMap;

use co_core::{
    Repo,
    RunRef,
    Sha,
    ShortSha as _,
};
use co_github::{
    ActionsRun,
    FormError,
    Gh,
    GitHub as _,
    GitHubError,
    Placed,
    Publication,
    StartForm,
    WorkflowRef,
};

use crate::{
    button::{
        Act,
        Buttons,
        Doing,
        Meaning,
        Shown,
        ShownPart,
    },
    queue::HeldPr,
};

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
    /// It can't, for members hold requests that its pull request joins.
    Held {
        /// The holds.
        by: Vec<HeldPr>,
        /// What else stops it, one reason each.
        why: Vec<String>,
    },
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
    /// The repository has no such branch.
    #[error("{repo} has no branch {branch}")]
    NoBranch {
        /// The repository.
        repo: Repo,
        /// The branch.
        branch: String,
    },
    /// The branch has no such workflow.
    #[error("{branch} has no workflow {workflow}")]
    NoWorkflow {
        /// The workflow.
        workflow: WorkflowRef,
        /// The branch.
        branch: String,
    },
    /// The workflow doesn't start with those inputs.
    #[error(transparent)]
    Form(#[from] FormError),
    /// GitHub did not answer.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
}

/// What a read of GitHub says of an act.
struct Found {
    /// What more the owner reads.
    more: Vec<ShownPart>,
    /// What it does; none where nobody wrote it down.
    says: Option<Meaning>,
    /// What may keep it from doing that.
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
    /// The act that starts `workflow` with `inputs` on `branch`, or on the repository's default one where none is named.
    /// It holds the defaults of the inputs left out too.
    pub fn start_of(
        &self,
        workflow: &WorkflowRef,
        branch: Option<&str>,
        inputs: BTreeMap<String, String>,
    ) -> Result<Act, FixedError> {
        let repo = &workflow.repo;
        let branch = match branch {
            Some(branch) => branch.to_owned(),
            None => self.github.repo_default_branch(repo)?,
        };
        let Some(head) = self.github.branch_head(repo, &branch)? else {
            let repo = repo.clone();
            return Err(FixedError::NoBranch { repo, branch });
        };
        let Some(text) = self
            .github
            .file_text(repo, &workflow.path(), head.as_str())?
        else {
            let workflow = workflow.clone();
            return Err(FixedError::NoWorkflow { workflow, branch });
        };
        Ok(Act::StartWorkflow {
            repo: repo.clone(),
            workflow: workflow.file.clone(),
            branch,
            head,
            inputs: StartForm::read(&text)?.filled(inputs)?,
        })
    }

    /// The act that lets `run` go on as it waits now: for `environment`, or for the one it waits for where none is named.
    pub fn approval_of(
        &self,
        run: &RunRef,
        environment: Option<&str>,
    ) -> Result<Act, FixedError> {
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
            more,
            says,
            doubts,
            stops,
        } = self.found(act)?;
        if !stops.is_empty() {
            return Ok(Look::Stopped(stops));
        }
        let shown = Shown::of(act.clone(), more, says, doubts);
        Ok(Look::Ready(Box::new(shown)))
    }

    /// What GitHub says of `act` now.
    fn found(&self, act: &Act) -> Result<Found, FixedError> {
        match act {
            Act::Merge { .. } | Act::Approve { .. } | Act::Comment { .. } => {
                Err(FixedError::PullRequest)
            }
            Act::StartWorkflow {
                repo,
                workflow,
                branch,
                head,
                inputs,
            } => {
                let stop = self.github.branch_stop(repo, branch, head)?;
                Ok(Found {
                    more: Vec::new(),
                    says: self.buttons.meaning(Doing::StartWorkflow {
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
                let mut stops = now.moved(*attempt, head);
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
                    says: told.and_then(|branch| {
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
            Act::Cancel { run, attempt, head } => {
                let now = self.github.run(run)?;
                let origin = Origin::of(&now, &run.repo);
                let mut stops = now.moved(*attempt, head);
                if now.completed() {
                    stops.push(format!("The run has ended already, as {}.", now.state()));
                }
                let mut more = origin.facts(&now);
                more.push(ShownPart::new("Stands", now.state()));
                Ok(Found {
                    more,
                    says: None,
                    doubts: Vec::new(),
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
                let mut stops = now.moved(*attempt, head);
                stops.extend(self.github.approval_stop(run, environment, true)?);
                let (branch, mut doubts) = self.followed(&run.repo, &origin, head)?;
                if now.event.hides_inputs() {
                    doubts.push(
                        "GitHub doesn't tell what the run was started with.".to_owned(),
                    );
                }
                Ok(Found {
                    more: origin.facts(&now),
                    says: branch.and_then(|branch| {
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
                title,
                prerelease,
                text,
                files,
            } => {
                let draft = self.github.release(repo, *release)?;
                let read = Publication {
                    tag,
                    head,
                    title,
                    prerelease: *prerelease,
                    text,
                    files,
                };
                let mut stops = draft.changed(&read);
                if !draft.draft {
                    stops.push("The release is published already.".to_owned());
                }
                stops.extend(self.github.tag_stop(repo, tag, head, &draft)?);
                let becomes = match prerelease {
                    true => "as a pre-release",
                    false => "as the latest release",
                };
                let says = format!(
                    "This publishes {tag} of {repo} {becomes}, for everybody who can read the repository. A workflow \
                     that waits for a release starts with it."
                );
                Ok(Found {
                    more: Vec::new(),
                    says: Some(Meaning {
                        says,
                        passkey: true,
                    }),
                    doubts: Vec::new(),
                    stops,
                })
            }
        }
    }

    /// The branch of ours whose workflow the run of `origin` at `head` follows, and that a newer
    /// commit stands there. None for a fork's, and for a tag, whose name GitHub gives as a branch's.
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
                let doubt = format!(
                    "{branch} has changed since this run, from {} to {}. This run uses the old version.",
                    head.short_sha(),
                    now.short_sha()
                );
                (Some(branch), vec![doubt])
            }
            Placed::Elsewhere => (None, Vec::new()),
        })
    }
}
