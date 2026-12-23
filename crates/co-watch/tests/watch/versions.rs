//! `versions.read`: which run's report is read and when, and what is answered when GitHub or the report fails.

use co_core::daemon::Serves as _;
use co_core::{At, Clock, Repo};
use co_fixtures::github::{Asked, FakeGitHub};
use co_fixtures::tasks::AT;
use co_github::{Conclusion, WorkflowRun};
use co_watch::versions::{Document, Gap, PERIOD, Source, Versions};
use jiff::Timestamp;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const REPO: &str = "acme-labs/deployment";
const WORKFLOW: &str = "versions.yml";
const ARTIFACT: &str = "versions";

/// A report as the check writes it: one image testnet is ahead on with leave to be, one the same on both.
const REPORT: &str = include_str!("fixtures/pinned-versions.json");

/// A clock the test moves, started at [`AT`].
struct Hands(Mutex<Timestamp>);

impl Clock for Hands {
    fn now(&self) -> Timestamp {
        *self.0.lock().expect("an unpoisoned clock")
    }
}

/// The route over a GitHub whose workflow ran as `pushed` and `scheduled` tell, newest first.
struct Desk {
    versions: Versions<FakeGitHub>,
    github: Arc<FakeGitHub>,
    clock: Arc<Hands>,
}

impl Desk {
    fn open(pushed: Vec<WorkflowRun>, scheduled: Vec<WorkflowRun>, files: &[(u64, &str)]) -> Desk {
        let files = files
            .iter()
            .map(|&(id, text)| ((id, ARTIFACT.to_owned()), text.to_owned()));
        let github = Arc::new(FakeGitHub {
            workflow_runs: Mutex::new([(started_by("push"), pushed), (started_by("schedule"), scheduled)].into()),
            run_files: files.collect(),
            ..FakeGitHub::default()
        });
        let clock = Arc::new(Hands(Mutex::new(AT.parse().expect("a moment"))));
        let source = Source {
            repo: REPO.parse::<Repo>().expect("a repo"),
            workflow: WORKFLOW.into(),
            artifact: ARTIFACT.into(),
        };
        Desk {
            versions: Versions::of(source, Arc::clone(&github), clock.clone()),
            github,
            clock,
        }
    }

    /// `run` is the newest a push started.
    fn pushes(&self, run: WorkflowRun) {
        let mut runs = self.github.workflow_runs.lock().expect("unpoisoned runs");
        runs.insert(started_by("push"), vec![run]);
    }

    fn read(&self) -> Document {
        self.versions.serve(()).expect("an answer")
    }

    /// How often the file of run `id` was read.
    fn fetched(&self, id: u64) -> usize {
        self.github.count(&Asked::RunFile(id, ARTIFACT.into()))
    }

    fn pass(&self, time: Duration) {
        *self.clock.0.lock().expect("an unpoisoned clock") += time;
    }
}

/// The runs of main's workflow that `event` started.
fn started_by(event: &str) -> [String; 4] {
    [REPO, WORKFLOW, event, "main"].map(str::to_owned)
}

/// Run `id`, ended as `conclusion` tells, or still going.
fn run(id: u64, conclusion: Option<Conclusion>) -> WorkflowRun {
    WorkflowRun {
        id,
        workflow: WORKFLOW.into(),
        url: page(id),
        started: at(),
        conclusion,
        attempt: 1,
    }
}

fn page(id: u64) -> String {
    format!("https://github.com/{REPO}/actions/runs/{id}")
}

fn at() -> At {
    AT.parse().expect("co's form of a time")
}

/// The newest run that ended is read, a failed one too, whichever event started it; one still going is not. Break:
/// ask for one event, or take a run without its end.
#[test]
fn the_newest_run_that_ended_is_read() {
    let pushed = vec![run(9, None), run(5, Some(Conclusion::Success))];
    let scheduled = vec![run(7, Some(Conclusion::Failure))];
    let desk = Desk::open(pushed, scheduled, &[(5, "{}"), (7, REPORT), (9, "{}")]);
    let document = desk.read();
    assert_eq!(document.failed, None);
    let report = document.report.expect("a report");
    assert_eq!((report.run, report.at), (page(7), at()));
    let [engine, postgres] = report.images.as_slice() else {
        panic!("two images: {:?}", report.images);
    };
    assert_eq!((engine.name.as_str(), engine.state), ("engine", Gap::TestnetAhead));
    assert_eq!(engine.testnet.newest.as_deref(), Some("1.9.31"));
    assert_eq!(engine.mainnet.newest.as_deref(), Some("1.9.30"));
    let hold = engine.hold.as_ref().expect("the leave");
    assert_eq!(
        (hold.owner.as_str(), hold.expires.to_string()),
        ("ada", "2026-12-31".into())
    );
    assert_eq!(engine.releases[0].tag, "engine-v1.9.31");
    assert_eq!((postgres.state, &postgres.hold), (Gap::Same, &None));
}

/// The runs are looked at again [`PERIOD`] after the last look, and a report already read is not fetched again. Break:
/// look at every ask, or fetch at every look.
#[test]
fn a_report_is_fetched_once() {
    let desk = Desk::open(vec![run(5, Some(Conclusion::Success))], Vec::new(), &[(5, REPORT)]);
    let first = desk.read();
    assert_eq!(desk.read(), first);
    desk.pass(PERIOD);
    assert_eq!(desk.read(), first);
    assert_eq!(desk.fetched(5), 1);
}

/// A report of another shape, or none kept, is a failure with its reason, tried again after [`PERIOD`] and not before.
/// Break: try again at every ask.
#[test]
fn a_look_that_fails_says_why() {
    for (text, why) in [
        (r#"{"schema": 2, "images": []}"#, "schema 2"),
        ("<html>", "expected value"),
    ] {
        let desk = Desk::open(vec![run(5, Some(Conclusion::Success))], Vec::new(), &[(5, text)]);
        let document = desk.read();
        assert_eq!(document.report, None);
        let failed = document.failed.expect("a reason");
        assert!(failed.contains(why), "{failed}");
        desk.read();
        assert_eq!(desk.fetched(5), 1);
        desk.pass(PERIOD);
        desk.read();
        assert_eq!(desk.fetched(5), 2);
    }
}

/// A newer run that kept no report leaves the last one standing, with the reason. Break: drop the report on a failure.
#[test]
fn a_failed_look_leaves_the_last_report() {
    let desk = Desk::open(vec![run(5, Some(Conclusion::Success))], Vec::new(), &[(5, REPORT)]);
    let first = desk.read();
    desk.pushes(run(6, Some(Conclusion::Cancelled)));
    desk.pass(PERIOD);
    let document = desk.read();
    assert_eq!(document.report, first.report);
    assert!(document.failed.is_some());
}

/// A rerun keeps its run's id and page and reports anew. Break: tell reports apart by the page alone.
#[test]
fn a_rerun_s_report_is_fetched() {
    let desk = Desk::open(vec![run(5, Some(Conclusion::Failure))], Vec::new(), &[(5, REPORT)]);
    desk.read();
    desk.pushes(WorkflowRun {
        started: "2026-12-31T10:00:00+00:00".parse().expect("co's form of a time"),
        attempt: 2,
        ..run(5, Some(Conclusion::Success))
    });
    desk.pass(PERIOD);
    desk.read();
    assert_eq!(desk.fetched(5), 2);
}
