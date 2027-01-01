//! How the checks of a PR's head stand.

use std::{
    collections::HashMap,
    hash::Hash,
};

use co_core::{
    At,
    Sha,
};
use indexmap::{
    IndexMap,
    IndexSet,
};
use serde::Deserialize;

use crate::github::{
    actions::RunStatus,
    graphql::{
        Author,
        Fragment,
        NeverStarted,
        Nodes,
        PR_BATCH,
        SizeRaw,
        merge_state::BranchRef,
    },
    login::Login,
    pull_request::{
        Ci,
        HeadCheck,
    },
    reader::Reader,
    stamp::Stamp,
    state::RollupState,
};

mod rollup;

pub(crate) use rollup::Rollup;
use rollup::{
    Context,
    status,
};

/// One PR of `checks.graphql`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChecksRaw {
    title: String,
    #[serde(flatten)]
    size: SizeRaw,
    head_ref_name: String,
    base_ref_name: String,
    #[serde(default)]
    base_repository: Option<Based>,
    #[serde(default)]
    base_ref: Option<RuledRef>,
    is_cross_repository: bool,
    author: Option<Author>,
    is_draft: bool,
    head: Nodes<CheckedNode>,
}

/// The repository of a base branch, by its default branch; none on an empty one.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Based {
    default_branch_ref: Option<BranchRef>,
}

/// A base branch by the rules on it; none on one that was deleted.
#[derive(Debug, Deserialize)]
struct RuledRef {
    rules: Option<Nodes<Rule>>,
}

/// A rule of a branch, by its parameters; none on a rule that has none.
#[derive(Debug, Deserialize)]
struct Rule {
    parameters: Option<RuleParameters>,
}

/// The checks a rule requires; none on a rule of another kind.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RuleParameters {
    #[serde(default)]
    required_status_checks: Vec<RequiredCheck>,
}

#[derive(Debug, Deserialize)]
struct RequiredCheck {
    context: String,
}

impl RuledRef {
    /// The name of each check its rules require.
    fn required(self) -> Vec<String> {
        let rules = self.rules.map(|rules| rules.nodes).unwrap_or_default();
        let checks = rules.into_iter().filter_map(|rule| rule.parameters);
        let names = checks.flat_map(|asked| asked.required_status_checks);
        first_of_each(names.map(|check| check.context))
    }
}

#[derive(Debug, Deserialize)]
struct CheckedNode {
    commit: CheckedCommit,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckedCommit {
    oid: Sha,
    status_check_rollup: Option<Rollup>,
    /// GitHub leaves one empty that it can't tell of yet, as right after a push.
    check_suites: Option<Nodes<Option<Started>>>,
}

/// A suite of the commit, by the workflow that runs it; none for another app's, which may never run a check.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Started {
    id: String,
    #[serde(default, deserialize_with = "status")]
    status: Option<RunStatus>,
    created_at: Option<Stamp>,
    workflow_run: Option<StartedRun>,
}

#[derive(Debug, Deserialize)]
struct StartedRun {
    event: String,
    workflow: NamedWorkflow,
}

#[derive(Debug, Deserialize)]
struct NamedWorkflow {
    id: String,
    name: String,
}

impl CheckedCommit {
    /// What the head's checks wait for and GitHub's rollup leaves out: each workflow that goes on while none of its
    /// listed jobs does, and before the first workflow, that one, while the head's checks are fresh at `now`.
    fn to_come(&self, now: At) -> ToCome {
        let contexts = self
            .status_check_rollup
            .as_ref()
            .map(Rollup::newest)
            .unwrap_or_default();
        let mut newest = IndexMap::new();
        let suites = self.check_suites.iter().flat_map(|suites| &suites.nodes);
        for suite in suites.flatten() {
            let Some(run) = &suite.workflow_run else {
                continue
            };
            let made = |suite: &Started| suite.created_at.map(|stamp| stamp.0);
            let held = newest
                .entry((&run.event, &run.workflow.id))
                .or_insert((suite, run));
            if made(suite) >= made(held.0) {
                *held = (suite, run);
            }
        }
        if newest.is_empty() {
            let last = contexts.iter().filter_map(|context| context.ended()).max();
            let fresh = last.is_some_and(|last| now < Ci::settled(last));
            return match fresh {
                true => ToCome::First,
                false => ToCome::Workflows(Vec::new()),
            };
        }
        let goes_on = |id: &str| {
            let mut own = contexts
                .iter()
                .filter(|context| context.suite().is_some_and(|suite| suite.id == id));
            own.any(|context| !context.failed() && !context.passed())
        };
        let open = newest
            .into_values()
            .filter(|(suite, _)| {
                suite.status != Some(RunStatus::Completed) && !goes_on(&suite.id)
            })
            .map(|(_, run)| format!("workflow {}", run.workflow.name));
        ToCome::Workflows(open.collect())
    }
}

/// What a head's checks wait for and GitHub's rollup leaves out.
enum ToCome {
    /// Its first workflow, which GitHub may still make.
    First,
    /// These workflows, each by its name.
    Workflows(Vec<String>),
}

impl ToCome {
    /// How each is called beside the names of the checks.
    fn names(&self) -> impl Iterator<Item = &str> {
        let (first, workflows) = match self {
            ToCome::First => (Some(Ci::FIRST_WORKFLOW), &[][..]),
            ToCome::Workflows(workflows) => (None, &workflows[..]),
        };
        first
            .into_iter()
            .chain(workflows.iter().map(String::as_str))
    }
}

impl ChecksRaw {
    /// Whether the base is the default branch of its repository.
    pub(crate) fn based_on_default(&self) -> bool {
        let based = self.base_repository.as_ref();
        let default = based.and_then(|based| based.default_branch_ref.as_ref());
        default.is_some_and(|default| default.name == self.base_ref_name)
    }

    /// Whether GitHub tells of each suite of its head: one it leaves empty may be a workflow that goes on.
    pub(crate) fn tells_all(&self) -> bool {
        let suites = self
            .head
            .nodes
            .iter()
            .flat_map(|node| &node.commit.check_suites);
        suites.flat_map(|suites| &suites.nodes).all(Option::is_some)
    }

    /// The id of each check run of its head that failed and that no later run took over.
    pub(crate) fn failed_runs(&self) -> impl Iterator<Item = &str> {
        let rollups = self
            .head
            .nodes
            .iter()
            .filter_map(|node| node.commit.status_check_rollup.as_ref());
        let newest = rollups.flat_map(Rollup::newest);
        newest.filter(|c| c.failed()).filter_map(Context::run)
    }
}

impl Fragment for ChecksRaw {
    const NAME: &'static str = "Checks";
    const TEXT: &'static str = include_str!("../../../graphql/checks.graphql");
    const BATCH: usize = PR_BATCH;
    // The App's token may not read a commit's statuses, which stand among its checks.
    const READER: Reader = Reader::Holder;
}

/// Names in their first order, each once.
fn first_of_each<N: Eq + Hash + Into<String>>(
    names: impl Iterator<Item = N>,
) -> Vec<String> {
    names
        .collect::<IndexSet<_>>()
        .into_iter()
        .map(Into::into)
        .collect()
}

impl Ci {
    /// From one PR of the Checks fragment and the jobs that GitHub never started, `unstarted`, by the ids of their check
    /// runs, as they stand at `now`; None for a PR with no commit.
    pub(crate) fn of(
        raw: ChecksRaw,
        unstarted: &HashMap<String, NeverStarted>,
        now: At,
    ) -> Option<Self> {
        let into_default = raw.based_on_default();
        let commit = raw.head.nodes.into_iter().next()?.commit;
        let rollup = commit.status_check_rollup.as_ref();
        let to_come = commit.to_come(now);
        let state = match rollup.and_then(Rollup::state) {
            None | Some(RollupState::Success) if to_come.names().next().is_some() => {
                Some(RollupState::Pending)
            }
            state => state,
        };
        let contexts = rollup.map(Rollup::newest).unwrap_or_default();
        let runs = || contexts.iter().copied();
        let never = |c: &Context| {
            let run = c.run().filter(|_| !c.cancelled())?;
            unstarted.get(run).copied()
        };
        let refused = |c: &Context| never(c) == Some(NeverStarted::Billing);
        // Two workflows may each run a check of one name: none where one of them ran and failed.
        let why = |name: &str| {
            let mut failed = runs().filter(|c| c.name() == name && c.failed());
            failed.try_fold(NeverStarted::Billing, |why, c| Some(why.max(never(c)?)))
        };
        let failing = first_of_each(runs().filter(|c| c.failed()).map(Context::name));
        let kept = |by: NeverStarted| {
            let names = failing.iter().filter(|name| why(name) == Some(by));
            names.cloned().collect()
        };
        let failed_itself =
            |name: &str| runs().any(|c| c.name() == name && c.failed() && !c.cancelled());
        let failed = || {
            let red = runs().filter(|c| c.failed() && !refused(c));
            red.filter_map(Context::ended)
        };
        Some(Self {
            head: commit.oid,
            size: Some(raw.size.into()),
            draft: raw.is_draft,
            state,
            refused: kept(NeverStarted::Billing),
            unstarted: kept(NeverStarted::Otherwise),
            failing,
            failed: failed().min(),
            last_owed: runs()
                .filter(|c| !refused(c))
                .filter_map(Context::owed)
                .max(),
            cancelled: first_of_each(
                runs()
                    .filter(|c| c.cancelled())
                    .map(Context::name)
                    .filter(|name| !failed_itself(name)),
            ),
            running: first_of_each(
                runs()
                    .filter(|c| !c.failed() && !c.passed())
                    .map(Context::name)
                    .chain(to_come.names()),
            ),
            awaits_first: matches!(to_come, ToCome::First),
            required: raw.base_ref.map(RuledRef::required).unwrap_or_default(),
            tests: Vec::new(),
            opener: raw.author.map_or_else(Login::ghost, |a| a.login),
            title: raw.title,
            branch: raw.head_ref_name,
            base: raw.base_ref_name,
            into_default,
            cross: raw.is_cross_repository,
            passed: first_of_each(runs().filter(|c| c.passed()).map(Context::name)),
            checks: runs()
                .map(|c| HeadCheck {
                    name: c.name().to_owned(),
                    stands: c.stands(),
                })
                .collect(),
        })
    }
}
