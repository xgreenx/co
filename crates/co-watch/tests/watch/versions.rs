//! `versions.read`: which run's report is read and when, what is answered when GitHub or the report
//! fails, and what of it the page never shows.

use std::{
    fs,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    At,
    Build,
    daemon::Serves as _,
};
use co_fixtures::{
    clock::Hands,
    github::{
        Asked,
        FakeGitHub,
        TRUNK,
    },
    tasks::AT,
};
use co_github::{
    Conclusion,
    WorkflowRun,
};
use co_shown::Line;
use co_watch::versions::{
    Document,
    Failed,
    Gap,
    PERIOD,
    Versions,
};
use tempfile::TempDir;

use crate::judge::Judge;

/// What the sample's `page.toml` names.
const REPO: &str = "acme/deployment";
const WORKFLOW: &str = "versions.yml";
const ARTIFACT: &str = "versions";

/// A report as the check writes it: one image testnet is ahead on with leave to be, one the same on both.
const REPORT: &str = include_str!("fixtures/pinned-versions.json");

/// The route over a GitHub whose workflow ran as `pushed` and `scheduled` tell, newest first.
struct Desk {
    versions: Versions<FakeGitHub>,
    github: Arc<FakeGitHub>,
    judge: Arc<Judge>,
    clock: Arc<Hands>,
}

impl Desk {
    fn open(
        pushed: Vec<WorkflowRun>,
        scheduled: Vec<WorkflowRun>,
        files: &[(u64, &str)],
    ) -> Desk {
        Desk::over(Build::compiled(), pushed, scheduled, files)
    }

    /// The route whose one run kept `report`.
    fn keeping(report: &str) -> Desk {
        Desk::open(
            vec![run(5, Some(Conclusion::Success))],
            Vec::new(),
            &[(5, report)],
        )
    }

    fn over(
        build: Build,
        pushed: Vec<WorkflowRun>,
        scheduled: Vec<WorkflowRun>,
        files: &[(u64, &str)],
    ) -> Desk {
        let files = files
            .iter()
            .map(|&(id, text)| ((id, ARTIFACT.to_owned()), text.to_owned()));
        let github = Arc::new(FakeGitHub {
            workflow_runs: Mutex::new(
                [
                    (started_by("push"), pushed),
                    (started_by("schedule"), scheduled),
                ]
                .into(),
            ),
            run_files: files.collect(),
            ..FakeGitHub::default()
        });
        let clock = Arc::new(Hands::at(AT.parse().expect("a moment")));
        let judge = Arc::new(Judge::sample());
        Desk {
            versions: Versions::of(
                build,
                Arc::clone(&github),
                judge.clone(),
                clock.clone(),
            ),
            github,
            judge,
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
        self.clock.pass(time);
    }
}

/// The runs of the default branch's workflow that `event` started.
fn started_by(event: &str) -> [String; 4] {
    [REPO, WORKFLOW, event, TRUNK].map(str::to_owned)
}

/// Run `id`, ended as `conclusion` tells, or still going.
fn run(id: u64, conclusion: Option<Conclusion>) -> WorkflowRun {
    WorkflowRun {
        head: "a".repeat(40).parse().expect("a sha"),
        head_repo: REPO.to_owned(),
        id,
        workflow: WORKFLOW.into(),
        url: page(id),
        started: at(),
        changed: at(),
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
    assert_eq!((report.run.to_string(), report.at), (page(7), at()));
    let [engine, postgres] = report.images.as_slice() else {
        panic!("two images: {:?}", report.images);
    };
    assert_eq!(
        (engine.name.as_str(), engine.state),
        ("engine", Gap::FirstAhead)
    );
    assert_eq!(engine.first.as_ref().map(Line::as_str), Some("1.9.31"));
    assert_eq!(engine.second.as_ref().map(Line::as_str), Some("1.9.30"));
    let hold = engine.hold.as_ref().expect("the leave");
    assert_eq!(
        (
            hold.owner.as_ref().map(Line::as_str),
            hold.expires.to_string()
        ),
        (Some("ada"), "2026-12-31".into())
    );
    let link = hold.pr.as_ref().map(ToString::to_string);
    assert_eq!(
        link.as_deref(),
        Some("https://github.com/acme-labs/deployment/pull/7")
    );
    assert_eq!(engine.releases[0].as_str(), "engine-v1.9.31");
    assert_eq!((postgres.state, &postgres.hold), (Gap::Same, &None));
}

/// Break: swap the two networks.
#[test]
fn a_report_in_words_names_each_image_with_both_versions() {
    let told = Desk::keeping(REPORT).read().told().expect("a report");
    let mut lines = told.lines();
    assert_eq!(
        lines.next(),
        Some(&*format!(
            "The versions on testnet and mainnet, as of {AT}."
        ))
    );
    assert_eq!(lines.next(), Some("engine: testnet 1.9.31, mainnet 1.9.30"));
    assert_eq!(lines.count(), 1);
}

/// Breaks: read a place under another name than the settings give it, or call it so in what is told; take a report that
/// names other places, or two names for one place.
#[test]
fn a_repository_with_other_places_names_them_in_the_settings() {
    let places = |named: &str| {
        let folder = tempfile::tempdir().expect("a folder");
        let settings = format!(
            "unnamed = []\n[versions]\nrepository = \"{REPO}\"\nworkflow = \"{WORKFLOW}\"\nartifact = \"{ARTIFACT}\"\n\
             places = {named}\n"
        );
        fs::write(folder.path().join("page.toml"), settings).expect("the settings");
        folder
    };
    let over = |folder: &TempDir, report: &str| {
        let runs = vec![run(5, Some(Conclusion::Success))];
        Desk::over(Build::at(folder.path()), runs, Vec::new(), &[(5, report)])
    };
    let folder = places(r#"["staging", "production"]"#);
    let report = REPORT
        .replace("testnet", "staging")
        .replace("mainnet", "production");
    let document = over(&folder, &report).read();
    let told = document.told().expect("a report");
    assert!(
        told.starts_with("The versions on staging and production, as of "),
        "{told}"
    );
    assert!(
        told.contains("engine: staging 1.9.31, production 1.9.30\n"),
        "{told}"
    );
    let images = document.report.expect("a report").images;
    assert_eq!(images[0].state, Gap::FirstAhead);

    let failed = over(&folder, REPORT)
        .read()
        .failed
        .and_then(|failed| failed.why);
    let failed = failed.expect("a reason");
    assert!(failed.as_str().contains("unknown state"), "{failed}");
    let one = places(r#"["staging", "staging"]"#);
    let refusal = over(&one, &report)
        .versions
        .serve(())
        .expect_err("a refusal");
    assert!(refusal.to_string().contains("not two places"), "{refusal}");
}

/// The runs are looked at again [`PERIOD`] after the last look, and a report already read is not fetched again. Break:
/// look at every ask, or fetch at every look.
#[test]
fn a_report_is_fetched_once() {
    let desk = Desk::keeping(REPORT);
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
        let desk = Desk::keeping(text);
        let document = desk.read();
        assert_eq!(document.report, None);
        let failed = document
            .failed
            .and_then(|failed| failed.why)
            .expect("a reason");
        assert!(failed.as_str().contains(why), "{failed}");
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
    let desk = Desk::keeping(REPORT);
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
    let desk = Desk::open(
        vec![run(5, Some(Conclusion::Failure))],
        Vec::new(),
        &[(5, REPORT)],
    );
    desk.read();
    desk.pushes(WorkflowRun {
        started: "2026-12-31T10:00:00+00:00"
            .parse()
            .expect("co's form of a time"),
        changed: "2026-12-31T10:00:00+00:00"
            .parse()
            .expect("co's form of a time"),
        attempt: 2,
        ..run(5, Some(Conclusion::Success))
    });
    desk.pass(PERIOD);
    desk.read();
    assert_eq!(desk.fetched(5), 2);
}

/// An image is left out whole where any field of it names what the page never shows. Break: leave a field out of
/// `RawImage::shown`'s texts.
#[test]
fn an_image_that_names_the_unnamed_is_left_out() {
    for (field, hidden) in [
        (r#""name": "engine""#, r#""name": "engine-t8""#),
        (r#""newest": "1.9.31""#, r#""newest": "1.9.31-t8""#),
        (r#""newest": "1.9.30""#, r#""newest": "1.9.30-t8""#),
        ("Mainnet follows", "Mainnet follows T-0008"),
        (r#""owner": "ada""#, r#""owner": "ada, T-0008""#),
        ("acme-labs/deployment/pull/7", "acme/shop/pull/70"),
        (r#""tag": "engine-v1.9.31""#, r#""tag": "engine-t8""#),
    ] {
        let report = REPORT.replace(field, hidden);
        assert_ne!(report, REPORT, "{field}");
        let shown = Desk::keeping(&report)
            .read()
            .report
            .expect("a report")
            .images;
        let names: Vec<&str> = shown.iter().map(|image| image.name.as_str()).collect();
        assert_eq!(names, ["postgres"], "{hidden}");
    }
}

/// A text of the report is one plain line, its markup kept as text. Break: hand the report's text on.
#[test]
fn a_text_of_the_report_is_one_plain_line() {
    let report = REPORT.replace("Mainnet follows", r"<b>Mainnet\u202e</b>\nfollows");
    let shown = Desk::keeping(&report)
        .read()
        .report
        .expect("a report")
        .images;
    let hold = shown[0].hold.as_ref().expect("the leave");
    assert_eq!(
        hold.reason.as_ref().map(Line::as_str),
        Some("<b>Mainnet</b> follows")
    );
}

/// A failure whose reason names what the page never shows is told without it. Break: hand GitHub's words on.
#[test]
fn a_reason_that_names_the_unnamed_is_held_back() {
    let report = REPORT.replace(r#""state": "same""#, r#""state": "T-0008""#);
    assert_eq!(
        Desk::keeping(&report).read().failed,
        Some(Failed { why: None })
    );
}

/// Without the page's list nothing goes out, and GitHub is not asked. Break: answer unjudged.
#[test]
fn nothing_is_told_without_the_page_s_list() {
    let desk = Desk::keeping(REPORT);
    desk.judge.loses_the_list();
    assert!(desk.versions.serve(()).is_err());
    assert_eq!(desk.fetched(5), 0);
}

/// Settings that name no report are refused by name. Break: answer an empty report.
#[test]
fn settings_without_a_report_are_refused() {
    let folder = tempfile::tempdir().expect("a folder");
    fs::write(folder.path().join("page.toml"), "unnamed = []\n").expect("the settings");
    let desk = Desk::over(Build::at(folder.path()), Vec::new(), Vec::new(), &[]);
    let refusal = desk.versions.serve(()).expect_err("a refusal");
    assert!(refusal.to_string().contains("names no report"), "{refusal}");
}
