//! Which failed check runs are jobs that GitHub never started.

use serde::Deserialize;

/// One check run of `unstarted.graphql`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Unstarted {
    id: String,
    database_id: Option<u64>,
    /// A job's own page; of a check run that a program made, whatever page it named.
    details_url: Option<String>,
    steps: Option<Counted>,
    check_suite: Option<Suite>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Counted {
    total_count: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Suite {
    workflow_run: Option<OfRun>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OfRun {
    database_id: Option<u64>,
}

impl Unstarted {
    /// The fragment's name in `TEXT`.
    pub(crate) const NAME: &'static str = "Unstarted";
    /// The fragment's definition.
    pub(crate) const TEXT: &'static str =
        include_str!("../../../graphql/unstarted.graphql");
    /// Check runs per query: GitHub looks up at most 100 ids in one.
    pub(crate) const BATCH: usize = 100;

    /// The check run's id where it is a job without a step, which GitHub gives each job that got a machine: the account
    /// may not pay for more, or a person refused its deployment.
    pub(crate) fn id(self) -> Option<String> {
        let no_step = self
            .steps
            .as_ref()
            .is_some_and(|steps| steps.total_count == 0);
        (no_step && self.is_a_job()).then_some(self.id)
    }

    /// Whether it is a job of a workflow run. One that a program made in the name of a run has no steps either.
    fn is_a_job(&self) -> bool {
        let run = self
            .check_suite
            .as_ref()
            .and_then(|suite| suite.workflow_run.as_ref());
        let run = run.and_then(|run| run.database_id);
        let (Some(run), Some(job), Some(page)) =
            (run, self.database_id, &self.details_url)
        else {
            return false;
        };
        page.ends_with(&format!("/actions/runs/{run}/job/{job}"))
    }
}
