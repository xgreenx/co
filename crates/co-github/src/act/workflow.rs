//! The acts on a workflow's runs: a start, another attempt, an end, and the approval of a run that waits.

use std::collections::BTreeMap;

use co_core::{
    Conclusion,
    Repo,
    RunRef,
    Sha,
    company::OWNER_LOGIN,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    AskAgain,
    Gh,
    act::{
        Act,
        ActError,
        Before,
        OnGitHub,
        Ready,
        Stood,
        WorkflowFile,
    },
    github::{
        acts::Triggered,
        error::GitHubError,
        gh::Sign,
    },
};

/// An act on a run.
#[derive(Clone, Copy, Debug)]
pub(crate) enum OnRun<'a> {
    /// Starts one.
    Start {
        repo: &'a Repo,
        workflow: &'a WorkflowFile,
        branch: &'a str,
        head: &'a Sha,
        inputs: &'a BTreeMap<String, String>,
    },
    /// Runs one once more.
    Rerun {
        run: &'a RunRef,
        attempt: u32,
        head: &'a Sha,
    },
    /// Ends one that runs.
    Cancel {
        run: &'a RunRef,
        attempt: u32,
        head: &'a Sha,
    },
    /// Lets one into an environment.
    Approve {
        run: &'a RunRef,
        attempt: u32,
        environment: &'a str,
        head: &'a Sha,
    },
}

/// The body that starts a workflow.
#[derive(Serialize)]
struct Start<'a> {
    #[serde(rename = "ref")]
    on: String,
    inputs: &'a BTreeMap<String, String>,
    /// Without it GitHub answers with no body, and nothing names the run.
    return_run_details: bool,
}

/// GitHub's answer to a start.
#[derive(Deserialize)]
struct Started {
    workflow_run_id: u64,
}

/// The body that approves an environment.
#[derive(Serialize)]
struct Approved {
    environment_ids: [u64; 1],
    state: &'static str,
    comment: &'static str,
}

/// A body with nothing in it.
#[derive(Serialize)]
struct Nothing {}

impl<'a> OnRun<'a> {
    /// `act`, where it is one on a run.
    pub(crate) fn of(act: &'a Act) -> Option<OnRun<'a>> {
        match act {
            Act::StartWorkflow {
                repo,
                workflow,
                branch,
                head,
                inputs,
            } => Some(OnRun::Start {
                repo,
                workflow,
                branch,
                head,
                inputs,
            }),
            Act::Rerun { run, attempt, head } => Some(OnRun::Rerun {
                run,
                attempt: *attempt,
                head,
            }),
            Act::Cancel { run, attempt, head } => Some(OnRun::Cancel {
                run,
                attempt: *attempt,
                head,
            }),
            Act::ApproveRun {
                run,
                attempt,
                environment,
                head,
            } => Some(OnRun::Approve {
                run,
                attempt: *attempt,
                environment,
                head,
            }),
            _ => None,
        }
    }

    /// How `run` went; `hidden` where GitHub doesn't tell what it was started with, so its success is not the act's.
    fn went(run: Triggered, hidden: bool) -> Stood {
        let title = run.display_title.clone();
        let (link, by, run) = run.read();
        let state = run.state();
        if !run.completed() {
            return Stood::Runs {
                link,
                waits: run.waits(),
            };
        }
        if !run.passed() {
            return Stood::Never(format!("the run ended as {state}: {link}"));
        }
        if hidden {
            let why = format!(
                "{link} ended as {state}. GitHub names it {title:?} and doesn't tell the inputs it was started with"
            );
            return Stood::Unclear { why, again: false };
        }
        Stood::Done { link, by: Some(by) }
    }

    /// How the one run that a start gave went.
    fn started(run: Triggered, head: &Sha, hidden: bool) -> Stood {
        if run.head() == head {
            return OnRun::went(run, hidden);
        }
        let (link, _, run) = run.read();
        let on = format!("on {}, not on {head}", run.head_sha);
        match run.completed() {
            true => {
                Stood::Never(format!("it ran {on}, and ended as {}: {link}", run.state()))
            }
            false => Stood::Unclear {
                why: format!("it runs {on}: {link}"),
                again: true,
            },
        }
    }

    /// Why the act can't be done now.
    fn stops(self, github: &Gh, before: &Before) -> Result<Vec<String>, GitHubError> {
        Ok(match self {
            OnRun::Start {
                repo, branch, head, ..
            } => github
                .branch_stop(repo, branch, head)?
                .into_iter()
                .collect(),
            OnRun::Rerun { run, attempt, head } => {
                let now = github.run(run)?;
                let mut stops = now.moved(attempt, head);
                if !now.completed() {
                    stops.push("The run hasn't ended yet.".to_owned());
                }
                stops
            }
            OnRun::Cancel { run, attempt, head } => {
                let now = github.run(run)?;
                let mut stops = now.moved(attempt, head);
                if now.completed() {
                    stops.push(format!("The run has ended already, as {}.", now.state()));
                }
                stops
            }
            OnRun::Approve {
                run,
                attempt,
                environment,
                head,
            } => {
                let mut stops = github.run(run)?.moved(attempt, head);
                // GitHub tells the right to approve of the login that reads, which is the owner's.
                let owner =
                    before.by.as_deref() == Some(&*OWNER_LOGIN) && !before.program;
                stops.extend(github.approval_stop(run, environment, owner)?);
                stops
            }
        })
    }
}

impl OnGitHub for OnRun<'_> {
    fn before(
        &self,
        github: &Gh,
        _: AskAgain,
        before: Before,
    ) -> Result<Before, ActError> {
        let before = match *self {
            OnRun::Start { repo, workflow, .. } => {
                let runs = github.dispatched(repo, &workflow.to_string())?;
                Before {
                    newest: runs.iter().map(Triggered::id).max(),
                    ..before
                }
            }
            OnRun::Rerun { .. } | OnRun::Cancel { .. } => before,
            OnRun::Approve { run, .. } => Before {
                approvals: github.approvals(run)?,
                ..before
            },
        };
        let stops = self.stops(github, &before)?;
        match stops.is_empty() {
            true => Ok(before),
            false => Err(ActError::Stands(stops.join(" "))),
        }
    }

    fn stood(
        &self,
        github: &Gh,
        before: &Before,
        link: Option<&str>,
    ) -> Result<Stood, GitHubError> {
        let waits = |stops: Vec<String>| {
            Stood::Waits((!stops.is_empty()).then(|| stops.join(" ")))
        };
        match *self {
            OnRun::Start {
                repo,
                workflow,
                branch,
                head,
                ..
            } => {
                let given = link.and_then(|link| link.parse::<RunRef>().ok());
                if let Some(run) = given.filter(|run| run.repo == *repo) {
                    return Ok(OnRun::started(
                        github.triggered(&run)?,
                        head,
                        before.program,
                    ));
                }
                let runs = github.dispatched(repo, &workflow.to_string())?;
                let mut new = runs.into_iter().filter(|run| {
                    before.newest.is_none_or(|newest| run.id() > newest)
                        && run.branch() == branch
                        && before.names(&run.by())
                });
                Ok(match (new.next(), new.next()) {
                    (None, _) => waits(self.stops(github, before)?),
                    // Nothing but its start's answer ties a run to its inputs, so its link is told in words alone: given
                    // back as the act's, its success would count.
                    (Some(run), None) => match OnRun::started(run, head, true) {
                        Stood::Runs { link, .. } if !before.program => Stood::Unclear {
                            why: format!(
                                "{link} goes on, and GitHub doesn't tell the inputs it was started with"
                            ),
                            again: true,
                        },
                        stood => stood,
                    },
                    (Some(_), Some(_)) => Stood::Unclear {
                        why: format!("several new runs of {workflow} were started since"),
                        again: false,
                    },
                })
            }
            OnRun::Rerun { run, attempt, head } => {
                let now = github.triggered(run)?;
                let new = now.attempt().checked_sub(u64::from(attempt));
                Ok(match new {
                    Some(0) => waits(self.stops(github, before)?),
                    Some(1) if now.head() == head && before.names(&now.by()) => {
                        OnRun::went(now, false)
                    }
                    Some(1) | None => Stood::Never(format!(
                        "attempt {} is by {}: {run}",
                        now.attempt(),
                        now.by()
                    )),
                    Some(_) => Stood::Unclear {
                        why: format!(
                            "the run is at attempt {} already: {run}",
                            now.attempt()
                        ),
                        again: false,
                    },
                })
            }
            OnRun::Cancel { run, attempt, .. } => {
                let now = github.triggered(run)?;
                let (link, _, now) = now.read();
                Ok(match (now.attempt == u64::from(attempt), now.completed()) {
                    (true, false) => waits(self.stops(github, before)?),
                    // GitHub names nobody for a cancel: the run's end is all it shows of one.
                    (true, true) if now.conclusion == Some(Conclusion::Cancelled) => {
                        Stood::Done { link, by: None }
                    }
                    (true, true) => Stood::Never(format!(
                        "the run ended as {} before its cancel: {link}",
                        now.state()
                    )),
                    (false, _) => Stood::Unclear {
                        why: format!("the run is at attempt {} now: {link}", now.attempt),
                        again: false,
                    },
                })
            }
            OnRun::Approve {
                run, environment, ..
            } => {
                let mut answers = github.approvals(run)?;
                for old in &before.approvals {
                    if let Some(at) = answers.iter().position(|answer| answer == old) {
                        answers.swap_remove(at);
                    }
                }
                answers.retain(|answer| answer.environment == environment);
                Ok(match answers.as_slice() {
                    [] => waits(self.stops(github, before)?),
                    [answer] if answer.approved && before.names(&answer.by) => {
                        Stood::Done {
                            link: run.to_string(),
                            by: Some(answer.by.clone()),
                        }
                    }
                    [answer] => {
                        let said = if answer.approved {
                            "approved"
                        } else {
                            "rejected"
                        };
                        Stood::Never(format!("{} {said} {environment}: {run}", answer.by))
                    }
                    _ => Stood::Unclear {
                        why: format!("{environment} got several answers since: {run}"),
                        again: false,
                    },
                })
            }
        }
    }

    fn send(
        &self,
        github: &Gh,
        again: AskAgain,
        sign: Sign<'_>,
        _: Ready<'_>,
    ) -> Result<Option<String>, GitHubError> {
        match *self {
            OnRun::Start {
                repo,
                workflow,
                branch,
                head,
                inputs,
            } => {
                let start = Start {
                    // A tag may have the branch's name.
                    on: format!("refs/heads/{branch}"),
                    inputs,
                    return_run_details: true,
                };
                let route =
                    format!("repos/{repo}/actions/workflows/{workflow}/dispatches");
                let out = github.write("POST", &route, &start, sign)?;
                // Without its number the run is looked for in the workflow's list.
                let Ok(Started {
                    workflow_run_id: id,
                }) = serde_json::from_str(&out)
                else {
                    return Ok(None);
                };
                let run = RunRef {
                    repo: repo.clone(),
                    id,
                };
                // GitHub may not show a run yet that it has just made.
                let mut made = github.triggered(&run);
                if made.is_err() {
                    again.until(|| {
                        made = github.triggered(&run);
                        made.is_ok()
                    });
                }
                if made.is_ok_and(|run| run.head() != head) {
                    // The branch moved on just before the start. How the run ends is read, whatever GitHub answers.
                    drop(github.write(
                        "POST",
                        &format!("repos/{repo}/actions/runs/{id}/cancel"),
                        &Nothing {},
                        sign,
                    ));
                }
                Ok(Some(run.to_string()))
            }
            OnRun::Rerun { run, .. } => {
                let route = format!("repos/{}/actions/runs/{}/rerun", run.repo, run.id);
                github.write("POST", &route, &Nothing {}, sign)?;
                Ok(Some(run.to_string()))
            }
            OnRun::Cancel { run, .. } => {
                let route = format!("repos/{}/actions/runs/{}/cancel", run.repo, run.id);
                github.write("POST", &route, &Nothing {}, sign)?;
                Ok(Some(run.to_string()))
            }
            OnRun::Approve {
                run, environment, ..
            } => {
                let waits = github.waits(run)?;
                if let Some(waiting) = waits
                    .into_iter()
                    .find(|waiting| waiting.name == environment)
                {
                    let approved = Approved {
                        environment_ids: [waiting.id],
                        state: "approved",
                        comment: "",
                    };
                    let route = format!(
                        "repos/{}/actions/runs/{}/pending_deployments",
                        run.repo, run.id
                    );
                    github.write("POST", &route, &approved, sign)?;
                }
                Ok(None)
            }
        }
    }
}
