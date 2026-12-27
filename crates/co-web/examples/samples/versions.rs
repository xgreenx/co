//! `versions.read`: which image versions a repository pins for its two networks.

use std::sync::{
    Arc,
    Mutex,
};

use co_core::{
    Conclusion,
    daemon::Serves as _,
};
use co_fixtures::github::FakeGitHub;
use co_github::WorkflowRun;
use co_watch::versions::{
    Document,
    Versions,
};

use crate::{
    Company,
    HEAD,
    Hand,
    NOW,
    Outcome,
};

/// The report the repository's own check keeps.
const REPORT: &str = include_str!("versions.json");
const REPO: &str = "acme/site";
const WORKFLOW: &str = "versions.yml";
const ARTIFACT: &str = "versions";

pub(crate) fn sample() -> Outcome<Document> {
    let company = Company::of(&[])?;
    company.set(
        "page.toml",
        &format!(
            "unnamed = []\n[versions]\nrepository = \"{REPO}\"\nworkflow = \"{WORKFLOW}\"\nartifact = \"{ARTIFACT}\"\n"
        ),
    )?;
    let at = "2026-05-04T08:15:00+00:00".parse()?;
    let run = WorkflowRun {
        id: 7,
        workflow: WORKFLOW.into(),
        head: HEAD.parse()?,
        head_repo: REPO.to_owned(),
        url: format!("https://github.com/{REPO}/actions/runs/7"),
        started: at,
        changed: at,
        conclusion: Some(Conclusion::Success),
        attempt: 1,
    };
    let started_by = |event: &str| [REPO, WORKFLOW, event, "main"].map(str::to_owned);
    let github = FakeGitHub {
        workflow_runs: Mutex::new(
            [
                (started_by("push"), vec![run]),
                (started_by("schedule"), Vec::new()),
            ]
            .into(),
        ),
        run_files: [((7, ARTIFACT.to_owned()), REPORT.to_owned())].into(),
        ..FakeGitHub::default()
    };
    let versions = Versions::of(
        company.build(),
        Arc::new(github),
        company.screens(),
        Arc::new(Hand::at(NOW)?),
    );
    Ok(versions.serve(())?)
}
