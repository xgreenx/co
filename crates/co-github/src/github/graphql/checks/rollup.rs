//! The checks of a commit as GitHub lists them, and the newest run of each.

use std::hash::Hash;

use co_core::{
    At,
    Conclusion,
};
use indexmap::IndexMap;
use serde::{
    Deserialize,
    Deserializer,
};

use crate::github::{
    actions::RunStatus,
    graphql::Page,
    pull_request::{
        CheckStands,
        Outcome,
    },
    stamp::Stamp,
    state::RollupState,
};

#[derive(Debug, Deserialize)]
pub(crate) struct Rollup {
    state: Option<RollupState>,
    contexts: Option<Contexts>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Contexts {
    nodes: Vec<Context>,
    /// None where the query does not ask for it.
    page_info: Option<Page>,
}

/// A check's conclusion in GraphQL's spelling, uppercase; none for a check that runs.
fn uppercase<'de, D: Deserializer<'de>>(
    found: D,
) -> Result<Option<Conclusion>, D::Error> {
    let text = Option::<String>::deserialize(found)?;
    Ok(text.and_then(|text| text.to_lowercase().parse().ok()))
}

/// How far a check run got, in the same spelling.
pub(crate) fn status<'de, D: Deserializer<'de>>(
    found: D,
) -> Result<Option<RunStatus>, D::Error> {
    let text = Option::<String>::deserialize(found)?;
    Ok(text.map(|text| RunStatus::from(text.to_lowercase())))
}

impl Rollup {
    /// The newest run of each check, in the checks' first order. A run a later one took over stays in GitHub's list, and
    /// its end says nothing of the head any more. Once a workflow runs anew, each check of its run before is taken over,
    /// also one the new run has not come to: GitHub lists a job that waits for others only when it may start.
    pub(crate) fn newest(&self) -> Vec<&Context> {
        let listed = || self.contexts.iter().flat_map(|contexts| &contexts.nodes);
        let runs =
            Self::newest_by(listed(), |context| context.suite().map(Suite::source));
        let current = listed().filter(|context| {
            let suite = context.suite();
            suite.is_none_or(|suite| {
                runs.get(&Some(suite.source())).and_then(|run| run.suite()) == Some(suite)
            })
        });
        let checks = Self::newest_by(current, |context| {
            (context.name(), context.suite().map(|suite| &suite.id))
        });
        checks.into_values().collect()
    }

    /// The newest of the `contexts` that share a key.
    fn newest_by<'a, K: Eq + Hash>(
        contexts: impl Iterator<Item = &'a Context>,
        key: impl Fn(&'a Context) -> K,
    ) -> IndexMap<K, &'a Context> {
        let mut newest = IndexMap::new();
        for context in contexts {
            let held = newest.entry(key(context)).or_insert(context);
            if context.age() >= held.age() {
                *held = context;
            }
        }
        newest
    }

    /// Whether the commit has more checks than were read.
    pub(crate) fn is_cut(&self) -> bool {
        let page = self
            .contexts
            .as_ref()
            .and_then(|all| all.page_info.as_ref());
        page.is_some_and(|page| page.has_next_page)
    }

    /// How the checks stand together, by the newest run of each. GitHub's own word counts the runs before it, so it
    /// holds only while there are none.
    pub(crate) fn state(&self) -> Option<RollupState> {
        let newest = self.newest();
        let listed = self
            .contexts
            .as_ref()
            .map_or(0, |contexts| contexts.nodes.len());
        if newest.len() == listed {
            return self.state;
        }
        Some(if newest.iter().any(|context| context.failed()) {
            RollupState::Failure
        } else if newest.iter().all(|context| context.passed()) {
            RollupState::Success
        } else {
            RollupState::Pending
        })
    }
}

/// The check runs that one event started together.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Suite {
    pub(crate) id: String,
    created_at: Option<Stamp>,
    app: Option<SuiteApp>,
    workflow_run: Option<SuiteRun>,
}

impl Suite {
    /// What starts such a suite. Two workflows, or two events, may each run a check of one name, and neither run stands
    /// for the other.
    fn source(&self) -> (Option<&SuiteApp>, Option<&SuiteRun>) {
        (self.app.as_ref(), self.workflow_run.as_ref())
    }
}

/// The app that runs the checks of a suite.
#[derive(Debug, PartialEq, Eq, Hash, Deserialize)]
pub(crate) struct SuiteApp {
    slug: String,
}

/// The workflow a suite runs and the event that started it.
#[derive(Debug, PartialEq, Eq, Hash, Deserialize)]
pub(crate) struct SuiteRun {
    event: String,
    workflow: SuiteWorkflow,
}

#[derive(Debug, PartialEq, Eq, Hash, Deserialize)]
pub(crate) struct SuiteWorkflow {
    id: String,
}

/// One check of a rollup: a check run with its conclusion and its end, or a commit status with its state and when it was
/// set.
#[derive(Debug, Deserialize)]
#[serde(tag = "__typename", rename_all_fields = "camelCase")]
pub(crate) enum Context {
    CheckRun {
        id: String,
        name: String,
        #[serde(default, deserialize_with = "status")]
        status: Option<RunStatus>,
        #[serde(default, deserialize_with = "uppercase")]
        conclusion: Option<Conclusion>,
        started_at: Option<Stamp>,
        completed_at: Option<Stamp>,
        check_suite: Option<Box<Suite>>,
    },
    StatusContext {
        context: String,
        state: RollupState,
        created_at: Option<Stamp>,
    },
}

impl Context {
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::CheckRun { name, .. } => name,
            Self::StatusContext { context, .. } => context,
        }
    }

    /// The suite of a check run; none of a commit status.
    pub(crate) fn suite(&self) -> Option<&Suite> {
        match self {
            Self::CheckRun { check_suite, .. } => check_suite.as_deref(),
            Self::StatusContext { .. } => None,
        }
    }

    /// Its place among the runs it is told apart from, the newest last: by when its suite was made, since a late job of an
    /// older suite may start after the first ones of a newer. In one suite a run that waits to start is newer than each
    /// that started, and of two from one second the one that has not passed counts.
    fn age(&self) -> (Option<At>, bool, Option<At>, bool) {
        let made = self.suite().and_then(|suite| suite.created_at);
        let began = match self {
            Self::CheckRun {
                started_at,
                completed_at,
                ..
            } => started_at.or(*completed_at),
            Self::StatusContext { created_at, .. } => *created_at,
        };
        let [made, began] = [made, began].map(|stamp| stamp.map(|stamp| stamp.0));
        (made, began.is_none(), began, !self.passed())
    }

    /// When it ended, passed or failed.
    pub(crate) fn ended(&self) -> Option<At> {
        let ended = match self {
            Self::CheckRun { completed_at, .. } => completed_at,
            Self::StatusContext { created_at, .. } => created_at,
        };
        ended.map(|stamp| stamp.0)
    }

    /// How it ended; none where it said nothing of the commit, as a skipped one.
    pub(crate) fn outcome(&self) -> Option<Outcome> {
        match self {
            _ if self.failed() => Some(Outcome::Failed),
            Self::CheckRun { conclusion, .. } => {
                (*conclusion == Some(Conclusion::Success)).then_some(Outcome::Passed)
            }
            Self::StatusContext { .. } => self.passed().then_some(Outcome::Passed),
        }
    }

    /// How it stands, and since when. GitHub sets `startedAt` of a check run that waits to when its wait began.
    pub(crate) fn stands(&self) -> CheckStands {
        let (Self::CheckRun {
            started_at: set, ..
        }
        | Self::StatusContext {
            created_at: set, ..
        }) = self;
        let since = set.map(|stamp| stamp.0);
        match self {
            _ if self.passed() || self.failed() => CheckStands::Ended {
                outcome: self.outcome(),
                started: self.run().and(since),
                ended: self.ended(),
            },
            // One that GitHub gave up.
            Self::CheckRun {
                status: Some(RunStatus::Completed),
                ..
            } => CheckStands::Ended {
                outcome: None,
                started: since,
                ended: self.ended(),
            },
            Self::CheckRun {
                status: Some(RunStatus::Waiting | RunStatus::Other(_)),
                ..
            } => CheckStands::Waits(since),
            _ => CheckStands::Runs(since),
        }
    }

    /// Since when it is owed: a check that failed since it ended, one that runs since it started; none for one that
    /// passed.
    pub(crate) fn owed(&self) -> Option<At> {
        match self {
            _ if self.passed() => None,
            Self::CheckRun { started_at, .. } if !self.failed() => {
                started_at.map(|stamp| stamp.0)
            }
            _ => self.ended(),
        }
    }

    pub(crate) fn failed(&self) -> bool {
        match self {
            Self::CheckRun { conclusion, .. } => {
                conclusion.as_ref().is_some_and(Conclusion::failed)
            }
            Self::StatusContext { state, .. } => {
                matches!(state, RollupState::Failure | RollupState::Error)
            }
        }
    }

    /// Whether it is a check run someone, or a later run, cancelled.
    pub(crate) fn cancelled(&self) -> bool {
        matches!(
            self,
            Self::CheckRun {
                conclusion: Some(Conclusion::Cancelled),
                ..
            }
        )
    }

    pub(crate) fn passed(&self) -> bool {
        match self {
            Self::CheckRun { conclusion, .. } => {
                conclusion.as_ref().is_some_and(Conclusion::passed)
            }
            Self::StatusContext { state, .. } => *state == RollupState::Success,
        }
    }

    /// The id of a check run; none of a commit status.
    pub(crate) fn run(&self) -> Option<&str> {
        match self {
            Self::CheckRun { id, .. } => Some(id),
            Self::StatusContext { .. } => None,
        }
    }
}
