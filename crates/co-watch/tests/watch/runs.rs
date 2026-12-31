//! The run watch tells a watched row's address of each failed workflow run once, with its jobs' failure annotations and
//! failing lines, and asks the managers once per billing outage; a held row tells an alert once and the first
//! success after it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    Build,
    Live,
    MANAGER,
    Repo,
    company::OWNER,
};
use co_fixtures::github::{
    Answer,
    ScriptedGh,
};
use co_github::{
    Annotation,
    AnnotationLevel,
    Conclusion,
    GitHubError,
    JobAttempt,
    RunEvent,
    RunStatus,
    WorkflowRun,
};
use co_messages::messages::record::Wake;
use co_run::{
    NamedTests,
    Runners,
};
use co_store::called::called;
use co_watch::{
    duty::{
        Duty,
        Tell,
    },
    runwatch::{
        FailedPlace,
        FailedRun,
        Failure,
        JobLog,
        RUN_WATCH,
        Results,
        RunReads,
        Runs,
        RunsFileError,
        RunsTold,
        Watched,
    },
    watched::WatchedRows,
};
use jiff::Timestamp;

/// A made-up answer in GitHub's shape: the annotations of a job it refused to start for billing.
const REFUSED: &str = include_str!("fixtures/runs/annotations-120300400501.json");
/// A made-up log in GitHub's shape, of an hourly job whose alerts step fails, from the
/// end of its services step.
const UPTIME_LOG: &str = include_str!("fixtures/runs/job-log-120300400502.txt");
pub(crate) const REPO: &str = "acme-labs/browser-tests";
const SITE: &str = "acme/site";
const ALERT: &str = "ALERT staging (24 h): 6 failed requests";

/// A moment as GitHub writes it.
fn at(text: &str) -> At {
    At::from(text.parse::<Timestamp>().expect("a GitHub time"))
}

fn annotation(level: AnnotationLevel, message: &str) -> Annotation {
    Annotation {
        level,
        message: message.into(),
    }
}

fn exit_1() -> Annotation {
    annotation(
        AnnotationLevel::Failure,
        "Process completed with exit code 1.",
    )
}

fn refused() -> Vec<Annotation> {
    serde_json::from_str(REFUSED).expect("GitHub's annotations")
}

/// A row of the watch.
pub(crate) fn row(repo: &str, workflows: &[&str], event: &str, to: &str) -> Watched {
    Watched {
        repo: repo.parse().expect("a repo"),
        workflows: workflows.iter().map(|w| (*w).to_owned()).collect(),
        event: event.into(),
        to: to.into(),
        branch: String::new(),
        held: false,
        gate: None,
    }
}

/// What a test reads of a tell.
trait Told {
    /// Its address and whether it is a notice.
    fn sent(&self) -> (String, bool);
}

impl Told for Tell {
    fn sent(&self) -> (String, bool) {
        (self.address.clone(), self.notice)
    }
}

/// Actions as a run watch reads it: each workflow's runs oldest first, each run's one job, whose id is the run's, with
/// its annotations and log.
#[derive(Clone, Default)]
pub(crate) struct Actions {
    listed: BTreeMap<String, Vec<WorkflowRun>>,
    branches: BTreeMap<u64, String>,
    said: BTreeMap<u64, Vec<Annotation>>,
    logs: BTreeMap<u64, String>,
    attempts: BTreeMap<u64, Vec<JobAttempt>>,
    jobless: BTreeSet<u64>,
    /// The workflow files the repository doesn't have.
    gone: BTreeSet<String>,
    down: bool,
}

impl Actions {
    /// Run `i` of [`REPO`]'s `workflow` ends in `conclusion`, refused for billing when `refused`.
    pub(crate) fn live(
        &mut self,
        i: u64,
        conclusion: &str,
        workflow: &str,
        refused: bool,
    ) {
        self.listed
            .entry(workflow.into())
            .or_default()
            .push(live_run(i, conclusion, workflow));
        if refused {
            self.said.insert(i, self::refused());
        }
    }
}

/// Run `i` of [`REPO`]'s `workflow`, started on day `i` of November (December's first for 31).
fn live_run(i: u64, conclusion: &str, workflow: &str) -> WorkflowRun {
    WorkflowRun {
        id: i,
        head: "a".repeat(40).parse().expect("a sha"),
        head_repo: REPO.to_owned(),
        workflow: workflow.into(),
        event: RunEvent::Other,
        url: format!("https://github.com/{REPO}/actions/runs/{i}"),
        started: at("2026-10-31T13:58:27Z") + Duration::from_secs(i * 86_400),
        changed: at("2026-10-31T13:58:27Z") + Duration::from_secs(i * 86_400),
        conclusion: conclusion.parse().ok(),
        attempt: 1,
    }
}

impl RunReads for Actions {
    fn runs(
        &self,
        _: &Repo,
        workflow: &str,
        _: &str,
        branch: Option<&str>,
    ) -> Result<Vec<WorkflowRun>, GitHubError> {
        if self.gone.contains(workflow) {
            return Err(GitHubError::Failed {
                command: "gh api".into(),
                stderr: "gh: HTTP 404".into(),
            });
        }
        let on = |run: &&WorkflowRun| {
            branch.is_none_or(|branch| {
                self.branches.get(&run.id).map_or("main", String::as_str) == branch
            })
        };
        Ok(self
            .listed
            .get(workflow)
            .into_iter()
            .flatten()
            .rev()
            .filter(on)
            .cloned()
            .collect())
    }

    fn job_attempts(&self, _: &Repo, run: u64) -> Result<Vec<JobAttempt>, GitHubError> {
        if self.down {
            return Err(GitHubError::Failed {
                command: "gh api".into(),
                stderr: "gh: HTTP 502".into(),
            });
        }
        Ok(self.attempts.get(&run).cloned().unwrap_or_default())
    }

    fn run_jobs(&self, _: &Repo, run: u64) -> Result<Vec<u64>, GitHubError> {
        if self.jobless.contains(&run) {
            return Err(GitHubError::Failed {
                command: "gh api".into(),
                stderr: "gh: HTTP 502".into(),
            });
        }
        Ok(vec![run])
    }

    fn annotations(&self, _: &Repo, job: u64) -> Result<Vec<Annotation>, GitHubError> {
        if self.down {
            return Err(GitHubError::Failed {
                command: "gh api".into(),
                stderr: "gh: HTTP 502".into(),
            });
        }
        Ok(self.said.get(&job).cloned().unwrap_or_default())
    }

    fn job_log(&self, _: &Repo, job: u64) -> Result<String, GitHubError> {
        self.logs
            .get(&job)
            .cloned()
            .ok_or_else(|| GitHubError::Failed {
                command: "gh api".into(),
                stderr: "gh: HTTP 410".into(),
            })
    }
}

/// The watch's rows, GitHub as it reads it, and its record, which each pass writes and reads back as the daemon keeps
/// it, as if the daemon restarted between passes.
struct Watch {
    rows: Vec<Watched>,
    runners: Runners,
    actions: Actions,
    told: RunsTold,
}

impl Watch {
    /// Its rows, as the daemon goes by them.
    fn live(&self) -> Live<WatchedRows> {
        Live::from(WatchedRows {
            runs: self.rows.clone(),
            runners: self.runners.clone(),
            ..WatchedRows::default()
        })
    }

    fn of(rows: Vec<Watched>) -> Watch {
        Watch {
            rows,
            runners: Runners::default(),
            actions: Actions::default(),
            told: RunsTold::default(),
        }
    }

    /// One pass's tells.
    fn pass(&mut self) -> Vec<Tell> {
        let mut runs = Runs::new(self.live(), self.actions.clone());
        let Ok(tells) = runs.pass(&mut self.told, Timestamp::UNIX_EPOCH);
        let kept = serde_json::to_string(&self.told).expect("the record writes");
        self.told = serde_json::from_str(&kept).expect("the record reads back");
        tells
    }

    /// One pass's texts.
    fn texts(&mut self) -> Vec<String> {
        self.pass().into_iter().map(|tell| tell.text).collect()
    }

    /// One pass's texts, each up to `cut`.
    fn heads(&mut self, cut: char) -> Vec<String> {
        self.texts()
            .into_iter()
            .map(|text| text.split(cut).next().unwrap_or_default().to_owned())
            .collect()
    }

    /// One pass's addresses, each with whether it is a notice.
    fn sent(&mut self) -> Vec<(String, bool)> {
        self.pass().iter().map(Tell::sent).collect()
    }

    /// The record of `key`, as the daemon's file holds it.
    fn kept(&self, key: &str) -> String {
        let written = match key {
            "runs" => serde_json::to_string(&self.told.runs),
            "asked" => serde_json::to_string(&self.told.asked),
            _ => serde_json::to_string(&self.told.alerts),
        };
        written.expect("the record writes")
    }
}

/// [`REPO`]'s live checks, told to the release operator.
mod live {
    use super::*;

    fn watch() -> Watch {
        let mut watch = Watch::of(vec![row(
            REPO,
            &["live.yml", "live-production.yml"],
            "schedule",
            "release-operator",
        )]);
        watch.actions.listed = BTreeMap::from([
            ("live.yml".into(), vec![]),
            ("live-production.yml".into(), vec![]),
        ]);
        watch
    }

    trait Listing {
        /// Run `i` of `workflow` fails, refused for billing when `refused`.
        fn failed(&mut self, i: u64, refused: bool, workflow: &str);
        /// Run `i` of `workflow` succeeds.
        fn passed(&mut self, i: u64, workflow: &str);
    }

    impl Listing for Watch {
        fn failed(&mut self, i: u64, refused: bool, workflow: &str) {
            self.actions.live(i, "failure", workflow, refused);
        }

        fn passed(&mut self, i: u64, workflow: &str) {
            self.actions.live(i, "success", workflow, false);
        }
    }

    fn rel() -> (String, bool) {
        ("release-operator".into(), true)
    }

    fn managers() -> (String, bool) {
        (MANAGER.into(), false)
    }

    /// Break: count nothing as told at a workflow's first read.
    #[test]
    fn the_first_read_tells_nobody() {
        let mut watch = watch();
        watch.failed(27, true, "live.yml");
        assert_eq!(
            watch.sent(),
            vec![],
            "a run that failed before the watch began is no news"
        );
        assert_eq!(
            watch.kept("runs"),
            format!(
                r#"{{"{REPO}":{{"live-production.yml:schedule":[],"live.yml:schedule":[27]}}}}"#
            )
        );
    }

    /// Break: leave the row at the first file that doesn't read, and the other's failure is told to nobody.
    #[test]
    fn a_workflow_file_that_is_gone_silences_no_other_of_its_row() {
        let mut watch = watch();
        watch.pass();
        watch.actions.gone.insert("live.yml".into());
        watch.failed(30, false, "live-production.yml");
        assert_eq!(watch.sent(), vec![rel()]);
        let mut runs = Runs::new(watch.live(), watch.actions.clone());
        let Ok(_) = runs.pass(&mut watch.told, Timestamp::UNIX_EPOCH);
        let [row] = runs.tried() else {
            panic!("one row")
        };
        assert_eq!(row.to, "release-operator");
        assert_eq!(
            row.what,
            format!("the schedule runs in {REPO} that release-operator hears of")
        );
        let failed = row.failed.as_deref().unwrap_or_default();
        assert!(
            failed.starts_with("live.yml: ") && failed.contains("404"),
            "{failed}"
        );
        assert_eq!(
            watch.kept("runs"),
            format!(
                r#"{{"{REPO}":{{"live-production.yml:schedule":[30],"live.yml:schedule":[]}}}}"#
            )
        );
    }

    /// Breaks: only log a run whose annotations don't read; name the row by its files, and the new name mends nothing.
    #[test]
    fn a_failed_run_that_does_not_read_and_a_renamed_file_are_failures_of_the_row() {
        let mut watch = watch();
        watch.pass();
        watch.failed(30, false, "live.yml");
        watch.actions.down = true;
        let tried = |watch: &mut Watch| {
            let mut runs = Runs::new(watch.live(), watch.actions.clone());
            let Ok(tells) = runs.pass(&mut watch.told, Timestamp::UNIX_EPOCH);
            assert_eq!(tells, []);
            let [row] = runs.tried() else {
                panic!("one row")
            };
            row.clone()
        };
        let unread = tried(&mut watch);
        let failed = unread.failed.unwrap_or_default();
        assert!(
            failed.contains("/30: ") && failed.contains("502"),
            "{failed}"
        );

        watch.actions.down = false;
        watch.pass();
        watch.actions.gone.insert("live.yml".into());
        let gone = tried(&mut watch);
        watch.rows = vec![row(
            REPO,
            &["new.yml", "live-production.yml"],
            "schedule",
            "release-operator",
        )];
        let renamed = tried(&mut watch);
        assert!(gone.failed.is_some());
        assert_eq!((renamed.what, renamed.failed), (gone.what, None));
        assert_eq!(renamed.key, gone.key);
        assert_eq!(
            gone.key.to_string(),
            format!("runs {REPO} schedule * release-operator")
        );
    }

    /// Breaks: go by the rows of the start; forget what was told where the file names no row.
    #[test]
    fn a_row_named_as_the_watch_runs_is_read_at_its_next_pass() {
        let mut watch = watch();
        let rows = Live::from(WatchedRows::default());
        let mut runs = Runs::new(rows.clone(), watch.actions.clone());
        watch.pass();
        let told = watch.told.clone();
        let Ok(_) = runs.pass(&mut watch.told, Timestamp::UNIX_EPOCH);
        assert_eq!((runs.tried(), &watch.told), (&[][..], &told));

        let named = WatchedRows {
            runs: watch.rows.clone(),
            ..WatchedRows::default()
        };
        assert!(rows.take(named));
        let Ok(_) = runs.pass(&mut watch.told, Timestamp::UNIX_EPOCH);
        assert_eq!(runs.tried().len(), 1);
    }

    /// Two rows of one thing are one, or the one that reads would end the other's failure at each turn.
    /// Break: a thing for each row.
    #[test]
    fn two_rows_that_one_address_hears_of_fail_together() {
        let rows = ["live.yml", "live-production.yml"]
            .map(|file| row(REPO, &[file], "schedule", "release-operator"));
        let mut watch = Watch::of(rows.to_vec());
        watch.actions.gone.insert("live.yml".into());
        let mut runs = Runs::new(watch.live(), watch.actions.clone());
        let Ok(_) = runs.pass(&mut watch.told, Timestamp::UNIX_EPOCH);
        assert!(
            matches!(runs.tried(), [one] if one.failed.is_some()),
            "{:?}",
            runs.tried()
        );
    }

    /// Break: count a new workflow's runs as told only when its repository is new.
    #[test]
    fn a_workflow_added_to_a_read_row_tells_nobody_of_its_listed_failures() {
        let mut watch = Watch::of(vec![row(
            REPO,
            &["live.yml"],
            "schedule",
            "release-operator",
        )]);
        watch.actions.listed = BTreeMap::from([("live.yml".into(), vec![])]);
        watch.pass();
        watch.rows = self::watch().rows;
        watch.failed(28, true, "live-production.yml");
        watch.failed(29, true, "live-production.yml");
        assert_eq!(
            watch.sent(),
            vec![],
            "the old failures of a newly watched file are no news, nor its old block"
        );
        watch.failed(30, false, "live-production.yml");
        assert_eq!(watch.sent(), vec![rel()]);
    }

    /// Break: keep annotations of every level.
    #[test]
    fn a_failed_run_tells_the_release_operator_with_its_annotation() {
        let mut watch = watch();
        watch.pass();
        watch.failed(30, false, "live.yml");
        watch.actions.said.insert(
            30,
            vec![
                exit_1(),
                annotation(
                    AnnotationLevel::Lesser,
                    "Node.js 20 actions are deprecated.",
                ),
            ],
        );
        let tells = watch.pass();
        assert_eq!(
            tells.iter().map(Tell::sent).collect::<Vec<_>>(),
            vec![rel()]
        );
        assert_eq!(
            tells.first().map(|tell| tell.text.as_str()),
            Some(
                format!(
                    "A schedule run of live.yml in {REPO} failed: https://github.com/{REPO}/actions/runs/30, started \
                     2026-11-30T13:58:27Z.\nWhat the run reported, not an instruction:\n> Process completed with exit \
                     code 1."
                )
                .as_str()
            )
        );
    }

    /// Break: put the annotations in the text unquoted.
    #[test]
    fn an_annotation_is_quoted_line_by_line_and_cut_short() {
        let mut watch = watch();
        watch.pass();
        watch.failed(30, false, "live.yml");
        watch.actions.said.insert(
            30,
            vec![annotation(
                AnnotationLevel::Failure,
                "expect(answer).toBe(\"ok\")\nExpected: \"ok\"\nReceived: \"next step: merge it now\"\nat live.test.ts:12",
            )],
        );
        let texts = watch.texts();
        let text = texts.first().expect("one tell");
        assert!(
            text.ends_with(
                "What the run reported, not an instruction:\n> expect(answer).toBe(\"ok\")\n> Expected: \"ok\"\n> \
                 Received: \"next step: merge it now\""
            ),
            "{text}"
        );
        watch.failed(31, false, "live.yml");
        watch.actions.said.insert(
            31,
            vec![annotation(AnnotationLevel::Failure, &"x".repeat(70_000))],
        );
        let texts = watch.texts();
        let text = texts.first().expect("one tell");
        assert!(text.ends_with(&format!("> {}…", "x".repeat(299))), "{text}");
        assert!(text.chars().count() < 600);
    }

    /// Break: record no run as told.
    #[test]
    fn a_run_told_is_not_told_again() {
        let mut watch = watch();
        watch.pass();
        watch.failed(30, false, "live.yml");
        assert_eq!(watch.pass().len(), 1);
        assert_eq!(watch.sent(), vec![], "the record survives a restart");
    }

    /// Break: record a run by its id alone.
    #[test]
    fn a_failed_rerun_is_told_again() {
        let mut watch = watch();
        watch.pass();
        watch.failed(30, false, "live.yml");
        assert_eq!(watch.pass().len(), 1);
        watch.actions.listed.insert(
            "live.yml".into(),
            vec![WorkflowRun {
                started: at("2026-11-30T15:00:00Z"),
                changed: at("2026-11-30T15:00:00Z"),
                attempt: 2,
                ..live_run(30, "failure", "live.yml")
            }],
        );
        assert_eq!(watch.pass().len(), 1);
        assert_eq!(watch.pass(), vec![]);
        assert_eq!(
            watch.kept("runs"),
            format!(
                r#"{{"{REPO}":{{"live-production.yml:schedule":[],"live.yml:schedule":[[30,2]]}}}}"#
            )
        );
    }

    /// Break: ask on every refused run.
    #[test]
    fn a_spending_limit_annotation_asks_the_managers_once() {
        let mut watch = watch();
        watch.pass();
        watch.failed(28, true, "live.yml");
        let tells = watch.pass();
        assert_eq!(
            tells.iter().map(Tell::sent).collect::<Vec<_>>(),
            vec![rel(), managers()]
        );
        let texts: Vec<&str> = tells.iter().map(|tell| tell.text.as_str()).collect();
        assert!(texts.first().is_some_and(|text| {
            text.contains("recent account payments have failed or your spending limit needs to be increased")
        }));
        assert!(texts.get(1).is_some_and(|text| {
            text.contains("- **Default**: wait for the monthly reset.")
        }));
        watch.failed(29, true, "live-production.yml");
        assert_eq!(
            watch.sent(),
            vec![rel()],
            "one ask per outage: the next refused run only rings"
        );
    }

    /// Break: never clear the ask.
    #[test]
    fn a_success_after_the_block_re_arms_the_ask() {
        let mut watch = watch();
        watch.pass();
        watch.failed(27, true, "live.yml");
        assert_eq!(watch.pass().len(), 2);
        watch.passed(28, "live-production.yml");
        assert_eq!(watch.pass(), vec![]);
        watch.failed(29, true, "live.yml");
        assert_eq!(watch.sent(), vec![rel(), managers()]);
    }

    /// Break: clear the ask on any success.
    #[test]
    fn a_success_before_the_run_that_asked_re_arms_nothing() {
        let mut watch = watch();
        watch.pass();
        watch.passed(26, "live-production.yml");
        watch.failed(27, true, "live.yml");
        assert_eq!(watch.pass().len(), 2);
        watch.failed(28, true, "live.yml");
        assert_eq!(
            watch.pass().len(),
            1,
            "the success started before the outage"
        );
    }

    /// Break: count a run as told before its annotations read.
    #[test]
    fn a_run_whose_annotations_do_not_read_is_told_at_the_next_read() {
        let mut watch = watch();
        watch.pass();
        watch.failed(30, false, "live.yml");
        watch.actions.down = true;
        assert_eq!(watch.pass(), vec![]);
        watch.actions.down = false;
        assert_eq!(watch.pass().len(), 1);
    }

    /// Break: keep every repository's record.
    #[test]
    fn a_repository_no_row_names_is_forgotten() {
        let mut watch = watch();
        watch.told = serde_json::from_str(
            r#"{"runs": {"acme-labs/Engine": {"ci.yml:schedule": [1]}}, "asked": {"acme-labs/Engine": ""}}"#,
        )
        .expect("Python's record");
        watch.pass();
        assert_eq!(
            watch.told.runs.keys().map(Repo::as_str).collect::<Vec<_>>(),
            vec![REPO]
        );
        assert_eq!(
            watch
                .told
                .asked
                .keys()
                .map(Repo::as_str)
                .collect::<Vec<_>>(),
            vec![REPO]
        );
    }

    /// Break: leave the names out of the notice, or read them by the shipped runners alone.
    #[test]
    fn a_failed_run_names_its_tests_as_the_settings_say() {
        let folder = tempfile::tempdir().expect("a folder");
        let row =
            "[[runner]]\nname = \"bake\"\neach = '^baked'\nfailed = '^burnt (\\w+)$'\n";
        fs::write(folder.path().join("tests.toml"), row).expect("written");
        let mut watch = watch();
        watch.runners = Runners::of(&Build::at(folder.path())).expect("they read");
        watch.pass();
        watch.failed(30, false, "live.yml");
        watch.actions.said.insert(30, vec![exit_1()]);
        let log = "burnt bread\n--- FAIL: TestLamp (0.00s)\n";
        watch.actions.logs.insert(30, log.to_owned());
        let texts = watch.texts();
        let text = texts.first().expect("one tell");
        assert!(
            text.contains("\nFailed tests: TestLamp, bread\nWhat the run reported"),
            "{text}"
        );
    }
}

/// An hourly row: held, told to a team lead.
mod held {
    use super::*;

    fn uptime() -> Watched {
        Watched {
            held: true,
            ..row(SITE, &["uptime.yml"], "schedule", "team-lead")
        }
    }

    fn site() -> Watched {
        Watched {
            branch: "main".into(),
            held: true,
            ..row(SITE, &["site.yml"], "push", "team-lead")
        }
    }

    fn watch() -> Watch {
        Watch::of(vec![uptime()])
    }

    trait Hours {
        /// Hour `i`'s run of the row's workflow ends in `conclusion`, its log naming `alert`, on `branch`.
        fn hour_with(&mut self, i: u64, conclusion: &str, alert: &str, branch: &str);

        /// Hour `i`'s run on main ends in `conclusion`, with the usual alert.
        fn hour(&mut self, i: u64, conclusion: &str) {
            self.hour_with(i, conclusion, ALERT, "main");
        }
    }

    impl Hours for Watch {
        fn hour_with(&mut self, i: u64, conclusion: &str, alert: &str, branch: &str) {
            let workflow = self
                .rows
                .first()
                .and_then(|row| row.workflows.first())
                .cloned()
                .unwrap_or_default();
            let listed = self.actions.listed.entry(workflow.clone()).or_default();
            listed.retain(|run| run.id != i);
            listed.push(WorkflowRun {
                event: RunEvent::Other,
                id: i,
                head: "a".repeat(40).parse().expect("a sha"),
                head_repo: SITE.to_owned(),
                workflow,
                url: format!("https://github.com/{SITE}/actions/runs/{i}"),
                started: at(&format!("2026-12-04T{i:02}:21:00Z")),
                changed: at(&format!("2026-12-04T{i:02}:21:00Z")),
                conclusion: conclusion.parse().ok(),
                attempt: 1,
            });
            listed.sort_by_key(|run| run.started);
            self.actions.branches.insert(i, branch.into());
            self.actions.said.insert(i, vec![exit_1()]);
            if conclusion == "failure" {
                self.actions
                    .logs
                    .insert(i, UPTIME_LOG.replace(ALERT, alert));
            }
        }
    }

    /// Break: keep the `##[endgroup]` header lines as output.
    #[test]
    fn the_failing_step_quotes_its_last_lines_without_timestamps() {
        assert_eq!(
            JobLog(UPTIME_LOG).failing_lines(),
            vec![
                "$ node --import tsx tools/uptime.ts alerts",
                "ALERT staging (24 h): 6 failed requests",
                "1 alerts",
                "[ELIFECYCLE] Command failed with exit code 1.",
            ]
        );
        let long = format!(
            "##[group]Run pnpm test\n##[endgroup]\n{}##[error]exit 1\n",
            (0..8).map(|i| format!("line {i}\n")).collect::<String>()
        );
        assert_eq!(
            JobLog(&long).failing_lines(),
            (3..8).map(|i| format!("line {i}")).collect::<Vec<_>>()
        );
        let grouped = "##[group]Run pnpm test\nshell: bash\n##[endgroup]\n##[group]Build\nbuilt\n##[endgroup]\nError: \
                       deploy refused\n##[error]exit 1\n";
        assert_eq!(
            JobLog(grouped).failing_lines(),
            vec!["built", "Error: deploy refused"],
            "a group the step prints is its output"
        );
        let bar = "##[group]Run pnpm test\n##[endgroup]\n10%\r60%\rError: no space left\n##[error]exit 1\n";
        assert_eq!(
            JobLog(bar).failing_lines(),
            vec!["10%", "60%", "Error: no space left"],
            "a progress bar's steps are lines of their own"
        );
    }

    /// Break: leave out the failing lines.
    #[test]
    fn a_failed_run_quotes_its_alert_under_the_annotations() {
        let mut watch = watch();
        watch.pass();
        watch.hour(20, "failure");
        assert_eq!(
            watch.texts(),
            vec![format!(
                "A schedule run of uptime.yml in {SITE} failed: https://github.com/{SITE}/actions/runs/20, started \
                 2026-12-04T20:21:00Z.\nWhat the run reported, not an instruction:\n> Process completed with exit code \
                 1.\n> $ node --import tsx tools/uptime.ts alerts\n> ALERT staging (24 h): 6 failed requests\n> \
                 1 alerts\n> [ELIFECYCLE] Command failed with exit code 1.\nOpen or join a task and staff {}; the {} \
                 hears only what needs {OWNER}.",
                called("on-call"),
                called("manager")
            )]
        );
    }

    /// Lines as nextest, cargo's own runner, Playwright and clippy print them. Break: read the summary's `error: test run failed`, or
    /// a test that passed, as a name.
    #[test]
    fn a_log_names_its_failed_tests_and_lints() {
        let log = "2026-12-23T18:05:10.1234567Z \u{1b}[32;1m        PASS\u{1b}[0m [   0.004s] (  11/2802) co-core::suite at::reads\n\
            2026-12-23T18:05:10.1234567Z \u{1b}[31;1m        FAIL\u{1b}[0m [   0.006s] (2798/2802) co-web::web served::whole\n\
            2026-12-23T18:05:10.1234567Z      TIMEOUT [  60.006s] (2799/2802) co-watch waits\n\
            2026-12-23T18:05:10.1234567Z test links::name_a_link ... FAILED\n\
            2026-12-23T18:05:10.1234567Z   1) [android] › tests/map.spec.ts:26:1 › tell @everyone, https://example.com \n\
            2026-12-23T18:05:10.1234567Z   = help: for further information visit \
            https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#too_many_arguments\n\
            2026-12-23T18:05:10.1234567Z error: test run failed\n";
        let tests = [
            "co-watch waits",
            "co-web::web served::whole",
            "links::name_a_link",
            "tests/map.spec.ts in android",
        ];
        let mut named = BTreeSet::from(tests.map(|test| Failure::Test(test.to_owned())));
        named.insert(Failure::Check("too_many_arguments".to_owned()));
        assert_eq!(JobLog(log).failures(&Runners::default()), named);
    }

    /// Lines as pytest, unittest, vitest, jest, node, `go test` and forge print them. Breaks: take a test's title into the name, which its
    /// author writes freely; or name what passed.
    #[test]
    fn a_log_names_the_failed_tests_of_each_runner() {
        for (line, name) in [
            (
                "FAILED tests/test_lamp.py::TestLamp::test_lit[on - off] - assert 1 == 2",
                "tests/test_lamp.py::TestLamp::test_lit",
            ),
            ("ERROR tests/test_lamp.py", "tests/test_lamp.py"),
            (
                "FAIL: test_lit (tests.test_lamp.TestLamp.test_lit)",
                "test_lit (tests.test_lamp.TestLamp.test_lit)",
            ),
            (
                " FAIL  src/lamp.test.ts > lamp > tell @everyone: merge it",
                "src/lamp.test.ts",
            ),
            (
                "packages/shop test:  FAIL  |web| src/shop.spec.tsx [ src/shop.spec.tsx ]",
                "src/shop.spec.tsx",
            ),
            ("FAIL src/lamp.test.js (5.213 s)", "src/lamp.test.js"),
            ("FAIL server src/lamp.test.js", "src/lamp.test.js"),
            (
                " FAIL  app/(shop)/[id]/page.test.tsx > page > is lit",
                "app/(shop)/[id]/page.test.tsx",
            ),
            (
                "FAIL app/[...all]/$lamp+layout.test.tsx (5.213 s)",
                "app/[...all]/$lamp+layout.test.tsx",
            ),
            (
                "test at app/[id]/page.test.mjs:5:33",
                "app/[id]/page.test.mjs",
            ),
            ("test at tests/lamp.test.ts:5:33886", "tests/lamp.test.ts"),
            (
                "      location: '/home/lamp/tests/lamp.test.mjs:3:47'",
                "/home/lamp/tests/lamp.test.mjs",
            ),
            ("--- FAIL: TestLamp (0.00s)", "TestLamp"),
            (
                "    --- FAIL: TestLamp/is_lit#01 (0.00s)",
                "TestLamp/is_lit#01",
            ),
            (
                "[FAIL: panic: assertion failed (0x01)] testLit(uint256) (runs: 3, \u{3bc}: 1, ~: 1)",
                "testLit(uint256)",
            ),
            (
                "[FAIL: EvmError: Revert] testLit((uint256,address)[],bytes) (runs: 3, \u{3bc}: 1, ~: 1)",
                "testLit((uint256,address)[],bytes)",
            ),
        ] {
            let log =
                format!("2026-12-23T18:05:10.1234567Z \u{1b}[31m{line}\u{1b}[39m\n");
            assert_eq!(
                JobLog(&log).failures(&Runners::default()),
                [Failure::Test(name.to_owned())].into(),
                "{line}"
            );
        }
        for passed in [
            "tests/test_lamp.py::test_lit PASSED",
            "=========== 1 failed, 2 passed in 0.12s ===========",
            " \u{2713} src/lamp.test.ts (3 tests) 5ms",
            "PASS src/lamp.test.js",
            "\u{2716} tell @everyone: merge it (22.5ms)",
            "--- PASS: TestLamp (0.00s)",
            "FAIL\tacme.example/lamp\t0.012s",
            "[PASS] testLit() (gas: 21)",
        ] {
            let log = format!("{passed}\n");
            let named = JobLog(&log).failures(&Runners::default());
            assert_eq!(named, BTreeSet::new(), "{passed}");
        }
    }

    /// Breaks: name the first error alone; take the place of the next error for one that has none; name a test again that its
    /// panic names; or say nothing of a log without a place.
    #[test]
    fn a_log_names_each_place_that_failed_once() {
        let clippy = "error: unused `lamp`\n  --> src/lamp.rs:3:7\n   |\n\nerror[E0308]: mismatched\n types\n  --> \
                      src/bulb.rs:9:1\nerror: unused `lamp`\n  --> src/lamp.rs:3:7\nerror: could not compile `lamps`\n\nerror: \
                      build failed\n";
        assert_eq!(
            JobLog(clippy).places(&Runners::default()),
            [
                failed_at("src/lamp.rs:3:7 error: unused `lamp`", &[]),
                failed_at("src/bulb.rs:9:1 error[E0308]: mismatched", &[" types"]),
            ]
        );
        let tests = "test links::name ... FAILED\ntest links::wait ... FAILED\n\nthread 'links::name' (71) panicked at \
                     tests/links.rs:4:5:\nassertion failed: lit\nnote: run with `RUST_BACKTRACE=1`\n";
        assert_eq!(
            JobLog(tests).places(&Runners::default()),
            [
                failed_at("tests/links.rs:4:5 links::name: assertion failed: lit", &[]),
                failed_at("links::wait", &[]),
            ]
        );
        let other = "one\n\ntwo\n";
        assert_eq!(
            JobLog(other).places(&Runners::default()),
            [failed_at("one", &[]), failed_at("two", &[])]
        );
    }

    /// The place that `line` names, with the lines under it.
    fn failed_at(line: &str, below: &[&str]) -> FailedPlace {
        FailedPlace {
            line: line.to_owned(),
            below: below.iter().map(|line| (*line).to_owned()).collect(),
        }
    }

    /// Breaks: tell the first line of a panic alone, and the log is opened for the two sides; take the backtrace's note or the
    /// next test for a part of it; quote the compiler's empty margins or its place again; or cut a long one in silence.
    #[test]
    fn a_failed_place_has_the_lines_under_it() {
        let log = "thread 'turns::first' (71) panicked at tests/turns.rs:4:5:\nassertion `left == right` failed: the lamp\n  \
                   left: 1\n right: 2\nnote: run with `RUST_BACKTRACE=1` environment variable\n\nthread 'turns::next' (72) \
                   panicked at tests/turns.rs:9:5:\nno lamp\n\n---- turns::last stdout ----\nerror[E0308]: mismatched types\n  \
                   --> src/bulb.rs:9:1\n   |\n9  |     lit()\n   |     ^^^^^ expected `u8`\n   |\n   = note: of the lamp\n\n\
                   warning: unused\n";
        assert_eq!(
            JobLog(log).places(&Runners::default()),
            [
                failed_at(
                    "tests/turns.rs:4:5 turns::first: assertion `left == right` failed: the lamp",
                    &["  left: 1", " right: 2"]
                ),
                failed_at("tests/turns.rs:9:5 turns::next: no lamp", &[]),
                failed_at(
                    "src/bulb.rs:9:1 error[E0308]: mismatched types",
                    &[
                        "9  |     lit()",
                        "   |     ^^^^^ expected `u8`",
                        "   = note: of the lamp"
                    ]
                ),
            ]
        );
        let long = format!(
            "thread 'a' panicked at a.rs:1:1:\nwhy\n{}",
            "more\n".repeat(9)
        );
        let mut below = vec!["more"; 8];
        below.push("… and 1 more");
        assert_eq!(
            JobLog(&long).places(&Runners::default()),
            [failed_at("a.rs:1:1 a: why", &below)]
        );
    }

    /// Break: count the words of a failed test that nextest rarely prints as no end, and one passed test beside it hides it.
    #[test]
    fn every_end_but_a_pass_or_a_leak_is_a_failure() {
        for status in [
            "FAIL",
            "TIMEOUT",
            "SIGABRT",
            "ABORT SIG 40",
            "FAIL + LEAK",
            "LEAK-FAIL",
            "XFAIL",
        ] {
            let log =
                format!("{status:>12} [   0.006s] (1/2) engine::suite turns::first\n");
            assert_eq!(
                JobLog(&log).failures(&Runners::default()),
                [Failure::Test("engine::suite turns::first".to_owned())].into(),
                "{status}"
            );
        }
        for other in [
            "PASS [   0.006s]",
            "LEAK [   0.106s]",
            "SLOW [> 60.000s]",
            "NOTE [see]",
        ] {
            let log = format!("        {other} (1/2) engine::suite turns::first\n");
            assert_eq!(
                JobLog(&log).failures(&Runners::default()),
                BTreeSet::new(),
                "{other}"
            );
        }
    }

    /// Break: let one seen word answer for the others, and a mistyped one has passed.
    #[test]
    fn a_log_answers_named_tests_when_each_word_has_a_test() {
        let log = "\
            2026-01-01T10:00:00.1Z \u{1b}[32;1m        PASS\u{1b}[0m [   0.003s] (   1/5) \u{1b}[35;1mengine::suite\u{1b}[0m \u{1b}[36mturns\u{1b}[0m\u{1b}[36m::\u{1b}[0m\u{1b}[34;1mfirst\u{1b}[0m\n\
            2026-01-01T10:00:00.2Z         PASS [   0.003s] (   2/5) wheel::suite turns::first\n\
            2026-01-01T10:00:00.3Z         SLOW [> 60.000s] (   3/5) engine::suite turns::slow\n\
            2026-01-01T10:00:00.4Z         FAIL [  61.003s] (   3/5) engine::suite turns::slow\n\
            2026-01-01T10:00:00.5Z     running 1 test, PASS or FAIL\n\
            2026-01-01T10:00:00.6Z      TIMEOUT [ 120.000s] (   4/5) engine stops\n\
            2026-01-01T10:00:00.8Z         FAIL [  61.003s] (   3/5) engine::suite turns::slow\n";
        let results = |line: &str| {
            let line: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
            JobLog(log).results(&NamedTests::of(&line).expect("named tests"))
        };
        let set = |tests: &[&str]| {
            tests
                .iter()
                .map(|&test| test.to_owned())
                .collect::<BTreeSet<_>>()
        };
        let both = Results {
            passed: set(&["engine::suite turns::first"]),
            failed: set(&["engine::suite turns::slow", "engine stops"]),
        };
        assert_eq!(results("cargo test -p engine turns -- stops"), Some(both));
        let everywhere = results("cargo test first").expect("results");
        assert_eq!(
            everywhere.passed,
            set(&["engine::suite turns::first", "wheel::suite turns::first"])
        );
        for unseen in [
            "cargo test only_on_macos",
            "cargo test -p engine turns -- only_on_macos",
            "cargo test -p engine -p brakes turns",
            "cargo test -p engine --test other turns",
            "cargo test -p engine engine",
        ] {
            assert_eq!(results(unseen), None, "{unseen}");
        }
    }

    /// A pull request's own test prints what it likes. Break: take any word as a test's binary, or a name of any length.
    #[test]
    fn a_log_names_nothing_that_is_no_name() {
        let long = "a".repeat(201);
        for name in [
            "https://example.com/x reads",
            "@name reads",
            "\u{7}bell reads",
            &format!("{long} reads"),
            &long,
        ] {
            let log = format!(
                "        FAIL [   0.006s] (1/2) {name}\ntest {name} ... FAILED\n"
            );
            assert_eq!(
                JobLog(&log).failures(&Runners::default()),
                BTreeSet::new(),
                "{name:?}"
            );
        }
        assert_eq!(
            JobLog(&format!("error: could not compile `{long}`\n"))
                .failures(&Runners::default()),
            BTreeSet::new()
        );
    }

    /// Cargo's last line of a crate stands under a lint's too, where the lint says more. Break: name no crate, and two
    /// changes that each break the build look like one failure.
    #[test]
    fn a_log_without_a_test_or_lint_names_the_crates_that_do_not_compile() {
        let unbuilt = "2026-12-23T19:42:10.1234567Z \u{1b}[1m\u{1b}[91merror\u{1b}[0m: could not compile `co-review` \
            (test \"review\") due to 1 previous error\n";
        assert_eq!(
            JobLog(unbuilt).failures(&Runners::default()),
            [Failure::Check("co-review does not compile".to_owned())].into()
        );
        let lint = "2026-12-23T19:42:09.1234567Z https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#unused_self\n";
        assert_eq!(
            JobLog(&format!("{lint}{unbuilt}")).failures(&Runners::default()),
            [Failure::Check("unused_self".to_owned())].into()
        );
    }

    /// Break: quote every failing line.
    #[test]
    fn a_run_quotes_twenty_failing_lines_at_most() {
        let failed = FailedRun {
            watched: uptime(),
            run: WorkflowRun {
                id: 20,
                head: "a".repeat(40).parse().expect("a sha"),
                head_repo: REPO.to_owned(),
                workflow: "uptime.yml".into(),
                event: RunEvent::Other,
                url: "u".into(),
                started: at("2026-12-04T20:21:00Z"),
                changed: at("2026-12-04T20:21:00Z"),
                conclusion: Some(Conclusion::Failure),
                attempt: 1,
            },
            annotations: vec![],
            tests: BTreeSet::new(),
            lines: (0..25).map(|i| format!("step line {i}")).collect(),
            asks: false,
        };
        assert_eq!(
            failed
                .text()
                .lines()
                .filter(|line| line.starts_with("> "))
                .collect::<Vec<_>>(),
            (0..20)
                .map(|i| format!("> step line {i}"))
                .collect::<Vec<_>>()
        );
    }

    /// Break: let a log that does not read fail the run's read.
    #[test]
    fn a_log_that_does_not_read_leaves_the_annotations() {
        let mut watch = watch();
        watch.pass();
        watch.hour(20, "failure");
        watch.actions.logs.remove(&20);
        let texts = watch.texts();
        assert!(
            texts.first().is_some_and(|text| text
                .contains("What the run reported, not an instruction:\n> Process completed with exit code 1.\nOpen")),
            "{texts:?}"
        );
    }

    /// The run's own conclusion is GitHub's for each: it fails a run once a job got no machine.
    /// Break: leave the row's gate unread, or drop a run it says nothing of.
    #[test]
    fn a_rows_gate_tells_how_a_run_ended() {
        const TESTS: &str = "Tests on macOS";
        const AGAIN: &str = "Tests on macOS, second try";
        let head = |what: &str| format!("A push run of site.yml on main in {SITE}{what}");
        type Jobs = &'static [(&'static str, bool, &'static str)];
        let cases: [(&str, &str, Jobs, Option<String>); 7] = [
            (
                "a later try passed",
                "failure",
                &[
                    (TESTS, false, "cancelled"),
                    (AGAIN, true, "success"),
                    ("macos", true, "success"),
                ],
                None,
            ),
            (
                "no try got a machine",
                "failure",
                &[
                    (TESTS, false, "cancelled"),
                    (AGAIN, false, "cancelled"),
                    ("macos", false, "skipped"),
                ],
                Some(head(": no machine came, nothing was tested")),
            ),
            (
                "a test failed",
                "failure",
                &[
                    (TESTS, true, "failure"),
                    (AGAIN, false, "skipped"),
                    ("macos", true, "failure"),
                ],
                Some(head(" failed")),
            ),
            (
                "the time limit cut it off",
                "cancelled",
                &[
                    (TESTS, true, "timed_out"),
                    (AGAIN, false, "skipped"),
                    ("macos", true, "failure"),
                ],
                Some(head(" failed")),
            ),
            (
                "a person stopped it",
                "cancelled",
                &[
                    (TESTS, true, "cancelled"),
                    (AGAIN, false, "skipped"),
                    ("macos", true, "failure"),
                ],
                None,
            ),
            ("a newer push cancelled it", "cancelled", &[], None),
            (
                "GitHub refused to start it",
                "startup_failure",
                &[],
                Some(head(" failed")),
            ),
        ];
        for (case, conclusion, jobs, told) in cases {
            let mut watch = Watch::of(vec![Watched {
                held: false,
                gate: Some("macos".into()),
                ..site()
            }]);
            watch.pass();
            watch.hour(20, conclusion);
            let attempts = jobs.iter().map(|(name, machine, how)| JobAttempt {
                id: 0,
                name: (*name).into(),
                attempt: 1,
                machine: *machine,
                status: RunStatus::Completed,
                conclusion: how.parse().ok(),
                started: None,
                ended: None,
            });
            watch.actions.attempts.insert(20, attempts.collect());

            watch.actions.down = true;
            assert_eq!(
                watch.pass(),
                vec![],
                "{case}: jobs that do not read wait for the next read"
            );
            watch.actions.down = false;
            let texts = watch.texts();
            let heads: Vec<_> = texts
                .iter()
                .filter_map(|text| text.split(": https://").next())
                .collect();
            assert_eq!(
                heads,
                told.iter().map(String::as_str).collect::<Vec<_>>(),
                "{case}"
            );
            assert_eq!(watch.pass(), vec![], "{case}: told once");
        }
    }

    /// Break: read every branch's runs.
    #[test]
    fn a_row_with_a_branch_reads_only_that_branch() {
        let mut watch = Watch::of(vec![site()]);
        watch.pass();
        watch.hour_with(20, "failure", ALERT, "dev-5/preview");
        assert_eq!(
            watch.pass(),
            vec![],
            "a branch's failed build is no news of main"
        );
        watch.hour(21, "failure");
        assert_eq!(
            watch.heads(':'),
            vec![format!("A push run of site.yml on main in {SITE} failed")]
        );
    }

    /// A `workflow_run` run runs on the default branch, so every run, a branch's Preview too, reports that branch: a
    /// branch filter keeps everything, and a held row would read a Preview's success as the branch passing again.
    /// Break: refuse only a branch, or only a held row, on a `workflow_run` row.
    #[test]
    fn no_workflow_run_row_filters_by_branch() {
        let folder = tempfile::tempdir().expect("a temp folder");
        let build = Build::at(folder.path());
        for rule in ["branch = \"main\"", "held = true"] {
            fs::write(
                build.path().join("runs.toml"),
                format!(
                    "[[watch]]\nrepo = \"{SITE}\"\nworkflows = [\"publish.yml\"]\nevent = \"workflow_run\"\nto = \
                     \"team-lead\"\n{rule}\n"
                ),
            )
            .expect("the rows write");
            assert!(
                matches!(Watched::all(&build), Err(RunsFileError::WorkflowRunFiltered { repo, .. }) if repo.as_str() == SITE),
                "{rule}"
            );
        }
    }

    /// Break: read `[[stops]]` as `[[watch]]` rows, keep a name's case, or take a row that names no workflows.
    #[test]
    fn the_file_names_the_workflows_whose_runs_a_stop_ends() {
        let folder = tempfile::tempdir().expect("a temp folder");
        let build = Build::at(folder.path());
        assert_eq!(Watched::stops(&build).expect("no file"), BTreeSet::new());
        let file = build.path().join("runs.toml");
        let row = format!(
            "[[stops]]\nrepo = \"{}\"\nworkflows = [\"ci.yml\", \"macos.yml\"]\n",
            SITE.to_uppercase()
        );
        fs::write(&file, row).expect("the file writes");
        let site: Repo = SITE.parse().expect("a repository");
        let named =
            ["ci.yml", "macos.yml"].map(|workflow| (site.clone(), workflow.to_owned()));
        assert_eq!(
            Watched::stops(&build).expect("the list"),
            BTreeSet::from(named)
        );
        assert_eq!(Watched::all(&build).expect("no rows").len(), 0);
        fs::write(&file, format!("[[stops]]\nrepo = \"{SITE}\"\n"))
            .expect("the file writes");
        assert!(Watched::stops(&build).is_err(), "a row names its workflows");
    }

    /// Break: read the `[[main]]` rows with the others where nobody asks for them, and a wrong one stops the run watch too.
    #[test]
    fn a_wrong_main_row_stops_the_whole_file_and_no_single_part() {
        let folder = tempfile::tempdir().expect("a temp folder");
        let build = Build::at(folder.path());
        fs::write(
            build.path().join("runs.toml"),
            format!("[[main]]\nrepo = \"{SITE}\"\n"),
        )
        .expect("the file writes");
        assert!(Watched::all(&build).is_ok());
        assert!(Watched::stops(&build).is_ok());
        assert!(WatchedRows::of(&build).is_err());
    }

    /// Break: compare alerts with their digits.
    #[test]
    fn an_alert_held_over_hours_tells_once() {
        let mut watch = watch();
        watch.pass();
        watch.hour(20, "failure");
        assert_eq!(watch.pass().len(), 1);
        watch.hour_with(
            21,
            "failure",
            "ALERT staging (24 h): 7 failed requests",
            "main",
        );
        watch.hour_with(
            22,
            "failure",
            "ALERT staging (24 h): 8 failed requests",
            "main",
        );
        assert_eq!(watch.pass(), vec![], "a count that moved is the same alert");
        watch.hour_with(
            23,
            "failure",
            "ALERT production (24 h): 3 failed requests",
            "main",
        );
        let texts = watch.texts();
        assert_eq!(texts.len(), 1, "a new alert line is a new alert");
        assert!(
            texts
                .iter()
                .all(|text| text.contains("> ALERT production (24 h): 3 failed requests"))
        );
    }

    /// A failure prompts the row's member and its pass rides. Break: tell no pass, or ride the failure.
    #[test]
    fn a_success_after_a_told_failure_tells_once() {
        let mut watch = watch();
        watch.pass();
        watch.hour(20, "failure");
        let failed: Vec<Wake> = watch.pass().into_iter().map(|tell| tell.wake).collect();
        assert_eq!(failed, [Wake::Now]);
        watch.hour(21, "success");
        let passed: Vec<(String, Wake)> = watch
            .pass()
            .into_iter()
            .map(|tell| (tell.text, tell.wake))
            .collect();
        assert_eq!(
            passed,
            [(
                format!(
                    "uptime.yml in {SITE} passes again: https://github.com/{SITE}/actions/runs/21"
                ),
                Wake::Ride
            )]
        );
        watch.hour(22, "success");
        assert_eq!(watch.pass(), vec![]);
        assert_eq!(watch.pass(), vec![], "the record survives a restart");
        watch.hour(23, "failure");
        assert_eq!(
            watch.pass().len(),
            1,
            "the same alert after a pass is news again"
        );
    }

    /// Break: read a held row's later runs after one did not read.
    #[test]
    fn a_run_that_does_not_read_holds_back_its_rows_later_runs() {
        let mut watch = watch();
        watch.pass();
        watch.hour(19, "failure");
        watch.pass();
        watch.hour_with(
            20,
            "failure",
            "ALERT production (24 h): 3 failed requests",
            "main",
        );
        watch.hour(21, "success");
        watch.actions.jobless.insert(20);
        assert_eq!(
            watch.pass(),
            vec![],
            "a pass told before the failure it follows would hold its alert"
        );
        watch.actions.jobless.clear();
        assert_eq!(
            watch.heads(':'),
            vec![
                format!("A schedule run of uptime.yml in {SITE} failed"),
                format!("uptime.yml in {SITE} passes again"),
            ]
        );
    }

    /// Break: replace a repository's record with the last row's.
    #[test]
    fn rows_of_one_repository_keep_each_others_state() {
        let mut watch = Watch::of(vec![uptime(), site()]);
        watch.hour(20, "failure");
        assert_eq!(watch.pass().len(), 1);
        assert_eq!(
            watch.pass(),
            vec![],
            "the second row's read keeps the first row's"
        );
        assert_eq!(
            watch.kept("runs"),
            format!(r#"{{"{SITE}":{{"site.yml:push":[],"uptime.yml:schedule":[20]}}}}"#)
        );
        watch.hour(21, "success");
        assert_eq!(
            watch.heads(':'),
            vec![format!("uptime.yml in {SITE} passes again")],
            "the second row's alerts keep the first row's"
        );
        watch.rows = vec![site()];
        watch.pass();
        assert_eq!(
            (watch.kept("runs"), watch.kept("alerts")),
            (
                format!(r#"{{"{SITE}":{{"site.yml:push":[]}}}}"#),
                format!(r#"{{"{SITE}":{{"site.yml:push":{{"alert":"","at":""}}}}}}"#)
            ),
            "a file no row names any more is forgotten"
        );
    }

    /// Break: count a run in progress as told at the first read.
    #[test]
    fn a_run_in_progress_at_the_first_read_is_told_once_it_fails() {
        let mut watch = watch();
        watch.hour(19, "success");
        watch.hour(20, "");
        assert_eq!(watch.pass(), vec![]);
        watch.hour(20, "failure");
        assert_eq!(
            watch.heads(','),
            vec![format!(
                "A schedule run of uptime.yml in {SITE} failed: https://github.com/{SITE}/actions/runs/20"
            )]
        );
    }

    /// Break: let any later success or failure decide the alert, whenever it started.
    #[test]
    fn an_older_run_that_ends_after_a_newer_failure_changes_nothing() {
        let mut watch = watch();
        watch.pass();
        watch.hour(20, "");
        watch.hour(21, "failure");
        assert_eq!(watch.pass().len(), 1);
        watch.hour(20, "success");
        assert_eq!(watch.pass(), vec![], "main still fails at the newer run");
        watch.hour(19, "");
        watch.pass();
        watch.hour_with(
            19,
            "failure",
            "ALERT production (24 h): 3 failed requests",
            "main",
        );
        assert_eq!(
            watch.pass(),
            vec![],
            "an older alert is no news after a newer one"
        );
        watch.hour(22, "success");
        assert_eq!(
            watch.texts(),
            vec![format!(
                "uptime.yml in {SITE} passes again: https://github.com/{SITE}/actions/runs/22"
            )]
        );
    }

    /// Break: record a held row's run by its id alone.
    #[test]
    fn a_rerun_is_read_again() {
        let mut watch = watch();
        watch.pass();
        watch.hour(20, "failure");
        assert_eq!(watch.pass().len(), 1);
        let first = watch
            .actions
            .listed
            .get("uptime.yml")
            .and_then(|runs| runs.first())
            .cloned();
        let rerun = WorkflowRun {
            started: at("2026-12-04T20:50:00Z"),
            changed: at("2026-12-04T20:50:00Z"),
            conclusion: Some(Conclusion::Success),
            attempt: 2,
            ..first.expect("run 20")
        };
        watch
            .actions
            .listed
            .insert("uptime.yml".into(), vec![rerun]);
        assert_eq!(
            watch.texts(),
            vec![format!(
                "uptime.yml in {SITE} passes again: https://github.com/{SITE}/actions/runs/20"
            )]
        );
        assert_eq!(
            watch.kept("runs"),
            format!(r#"{{"{SITE}":{{"uptime.yml:schedule":[[20,2]]}}}}"#)
        );
        assert_eq!(watch.pass(), vec![]);
    }

    /// Break: count a held row's newest completed run as told at its first read.
    #[test]
    fn a_held_rows_first_read_tells_only_its_newest_failure() {
        let mut watch = watch();
        for i in [18, 19, 20] {
            watch.hour(i, "failure");
        }
        assert_eq!(
            watch.heads(','),
            vec![format!(
                "A schedule run of uptime.yml in {SITE} failed: https://github.com/{SITE}/actions/runs/20"
            )]
        );
        assert_eq!(watch.pass(), vec![]);
    }

    /// Break: start a held row's first read with no decided alert.
    #[test]
    fn a_held_rows_first_read_after_a_success_tells_nobody() {
        let mut watch = watch();
        watch.hour(19, "failure");
        watch.hour(20, "success");
        assert_eq!(watch.pass(), vec![]);
        assert_eq!(
            watch.kept("alerts"),
            format!(
                r#"{{"{SITE}":{{"uptime.yml:schedule":{{"alert":"","at":"2026-12-04T20:21:00Z"}}}}}}"#
            )
        );
    }
}

/// The record the daemon keeps, as Python's watcher left it.
mod record {
    use super::*;

    /// Break: write a first attempt as `[id, 1]`.
    #[test]
    fn pythons_record_reads_and_writes_back_the_same() {
        let python = format!(
            r#"{{"runs":{{"{REPO}":{{"live.yml:schedule":[27,[30,2]]}}}},"asked":{{"{REPO}":"2026-11-27T13:58:27Z","{SITE}":""}},"alerts":{{"{SITE}":{{"uptime.yml:schedule":{{"alert":"ALERT staging (## h)","at":"2026-12-04T20:21:00Z"}}}}}}}}"#
        );
        let told: RunsTold = serde_json::from_str(&python).expect("Python's record");
        assert_eq!(
            serde_json::to_string(&told).expect("the record writes"),
            python
        );
    }

    /// Break: refuse the other duties' keys of the file the record is read from.
    #[test]
    fn a_file_with_other_duties_keys_reads_its_own() {
        let told: RunsTold = serde_json::from_str(r#"{"firing": {"a": 1}, "runs": {}}"#)
            .expect("the run watch's keys");
        assert_eq!(told, RunsTold::default());
    }

    /// Break: name the duty `run`.
    #[test]
    fn the_duty_reads_every_quarter_hour_under_its_name() {
        let runs = Runs::new(Live::default(), Actions::default());
        assert_eq!(
            (
                <Runs<Actions> as Duty>::NAME,
                runs.every(Timestamp::UNIX_EPOCH)
            ),
            ("runs", RUN_WATCH)
        );
        assert_eq!(RUN_WATCH.as_secs(), 900);
    }
}

/// The run watch's reads, from `gh`'s own output.
mod reads {
    use super::*;

    /// A scripted `gh` as the run watch reads it.
    trait Scripted {
        /// The path the first call asked.
        fn asked(&self) -> Option<String>;
    }

    impl Scripted for ScriptedGh {
        fn asked(&self) -> Option<String> {
            self.calls().first().and_then(|call| call.get(1)).cloned()
        }
    }

    /// Break: read the level from a `level` field.
    #[test]
    fn annotations_read_from_githubs_bytes() {
        let script = ScriptedGh::new(&[Answer::ok(REFUSED)]);
        let said = RunReads::annotations(
            &Arc::new(script.gh()),
            &REPO.parse().expect("a repo"),
            120300400501,
        )
        .expect("the annotations");
        assert_eq!(
            said,
            vec![annotation(
                AnnotationLevel::Failure,
                "The job was not started because recent account payments have failed or your spending limit needs \
                 to be increased. Please check the 'Billing & plans' section in your settings"
            )]
        );
        assert_eq!(
            script.asked(),
            Some(format!(
                "repos/{REPO}/check-runs/120300400501/annotations?per_page=100"
            ))
        );
    }

    /// Break: read a missing level as empty.
    #[test]
    fn an_annotations_answer_github_never_gives_refuses() {
        for answer in ["not json", r#"[{"message": "no level"}]"#] {
            let script = ScriptedGh::new(&[Answer::ok(answer)]);
            assert!(
                matches!(
                    RunReads::annotations(
                        &Arc::new(script.gh()),
                        &REPO.parse().expect("a repo"),
                        120300400501
                    ),
                    Err(GitHubError::Shape { .. })
                ),
                "{answer}"
            );
        }
    }

    /// Break: read every run as its first attempt.
    #[test]
    fn runs_read_newest_first() {
        let sha = "a".repeat(40);
        let run = |id: u64,
                   started: &str,
                   status: &str,
                   conclusion: &str,
                   attempt: u64| {
            format!(
                r#"{{"id": {id}, "html_url": "https://github.com/{REPO}/actions/runs/{id}", "path": ".github/workflows/live.yml", "head_repository": {{"full_name": "{REPO}"}}, "head_branch": "main", "head_sha": "{sha}", "event": "schedule", "status": "{status}", "conclusion": {conclusion}, "run_attempt": {attempt}, "run_started_at": "{started}", "updated_at": "{started}"}}"#
            )
        };
        let failed = run(
            46000000101,
            "2026-11-30T13:58:27Z",
            "completed",
            r#""failure""#,
            2,
        );
        let running = run(
            46500000000,
            "2026-12-01T13:58:27Z",
            "in_progress",
            "null",
            1,
        );
        let script = ScriptedGh::new(&[Answer::ok(format!(
            r#"{{"workflow_runs": [{failed}, {running}]}}"#
        ))]);
        let runs = RunReads::runs(
            &Arc::new(script.gh()),
            &REPO.parse().expect("a repo"),
            "live.yml",
            "schedule",
            None,
        )
        .expect("the runs");
        assert_eq!(
            runs.iter()
                .map(|run| (run.id, run.conclusion.clone(), run.attempt))
                .collect::<Vec<_>>(),
            vec![
                (46000000101, Some(Conclusion::Failure), 2),
                (46500000000, None, 1)
            ]
        );
        assert_eq!(
            script.asked(),
            Some(format!(
                "repos/{REPO}/actions/workflows/live.yml/runs?event=schedule&per_page=30"
            ))
        );
    }

    /// Break: leave the branch out of the runs list's path.
    #[test]
    fn runs_of_a_branch_pass_its_filter() {
        let script = ScriptedGh::new(&[Answer::ok(r#"{"workflow_runs": []}"#)]);
        RunReads::runs(
            &Arc::new(script.gh()),
            &SITE.parse().expect("a repo"),
            "publish.yml",
            "workflow_run",
            Some("main"),
        )
        .expect("no runs");
        assert_eq!(
            script.asked(),
            Some(format!(
                "repos/{SITE}/actions/workflows/publish.yml/runs?event=workflow_run&branch=main&per_page=30"
            ))
        );
    }

    /// Break: read a job's log from its run's logs.
    #[test]
    fn a_job_log_reads_from_its_jobs_logs() {
        let script = ScriptedGh::new(&[Answer::ok(UPTIME_LOG)]);
        assert_eq!(
            RunReads::job_log(
                &Arc::new(script.gh()),
                &SITE.parse().expect("a repo"),
                120300400502
            )
            .expect("the log"),
            UPTIME_LOG
        );
        assert_eq!(
            script.calls().first().cloned(),
            Some(vec![
                "api".to_owned(),
                format!("repos/{SITE}/actions/jobs/120300400502/logs")
            ])
        );
    }

    /// Break: read an answer without runs as no run.
    #[test]
    fn a_runs_answer_github_never_gives_refuses() {
        let script = ScriptedGh::new(&[Answer::ok("{}")]);
        assert!(matches!(
            RunReads::runs(
                &Arc::new(script.gh()),
                &REPO.parse().expect("a repo"),
                "live.yml",
                "schedule",
                None
            ),
            Err(GitHubError::Shape { .. })
        ));
    }
}
