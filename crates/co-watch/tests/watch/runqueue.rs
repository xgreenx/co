//! What GitHub's jobs say of a command that the machine's queue was asked for.

use std::collections::BTreeSet;

use co_core::{
    Repo,
    RunRef,
    Sha,
};
use co_fixtures::github::FakeGitHub;
use co_github::{
    ActionsRun,
    Conclusion,
    JobAttempt,
    RunEvent,
    RunStatus,
};
use co_run::{
    Ci,
    Hosted,
    Job,
    Runs,
};
use co_watch::{
    event::GitHubEvent,
    hook::Kind,
    prs::Hears as _,
    runners::Runners,
    runqueue::{
        Answer,
        Asked,
        Said,
    },
    runwatch::{
        JobLog,
        Results,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};

const REPO: &str = "ada/engine";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const NAMED: &str = "cargo test -p engine turns";
const WHOLE: &str = "cargo test";
/// The end of a tests job's log, as `cargo nextest` writes it.
const LOG: &str = "\
2026-12-17T10:00:00.0000000Z         PASS [   0.003s] (1/3) engine::suite turns::first
2026-12-17T10:00:00.1000000Z         FAIL [   0.004s] (2/3) engine::suite turns::second
2026-12-17T10:00:00.2000000Z         PASS [   0.002s] (3/3) engine::suite brakes::first
";

/// GitHub with the runs of one commit.
struct Case {
    github: FakeGitHub,
    repo: Repo,
    commit: Sha,
}

impl Case {
    fn new() -> Case {
        Case {
            github: FakeGitHub::default(),
            repo: REPO.parse().expect("a repository"),
            commit: COMMIT.parse().expect("a commit"),
        }
    }

    /// One more workflow run of the commit, with each job's name, attempt and conclusion; the jobs' ids are the run's
    /// own and those after it.
    fn run(
        &mut self,
        id: u64,
        event: RunEvent,
        jobs: &[(&str, u64, Option<Conclusion>)],
    ) {
        let runs = self
            .github
            .head_runs_at
            .entry((REPO.to_owned(), COMMIT.to_owned()))
            .or_default();
        runs.insert(
            0,
            ActionsRun {
                path: ".github/workflows/ci.yml".to_owned(),
                head_repo: REPO.to_owned(),
                head_branch: "brakes".to_owned(),
                head_sha: self.commit.clone(),
                status: RunStatus::Completed,
                conclusion: None,
                event,
                id,
                attempt: 1,
            },
        );
        let jobs = jobs
            .iter()
            .zip(id..)
            .map(|((name, attempt, conclusion), id)| JobAttempt {
                id,
                name: (*name).to_owned(),
                attempt: *attempt,
                machine: true,
                status: RunStatus::Completed,
                conclusion: conclusion.clone(),
                started: None,
                ended: None,
            });
        self.github
            .attempts
            .insert((REPO.to_owned(), id), jobs.collect());
    }

    fn log(&mut self, job: u64, text: &str) {
        self.github
            .logs
            .insert((REPO.to_owned(), job), text.to_owned());
    }

    fn said(&self, command: &str) -> Said {
        let ci: Ci = toml::from_str(
            "check = \"ci\"\ntests = \"Tests\"\ncovers = [\"cargo test\"]",
        )
        .expect("settings");
        let command: Vec<String> =
            command.split_whitespace().map(str::to_owned).collect();
        let asked = Asked {
            ci: &ci,
            repo: &self.repo,
            commit: &self.commit,
            command: &command,
        };
        asked.said(&self.github).expect("an answer")
    }

    fn link(&self, id: u64) -> RunRef {
        RunRef {
            repo: self.repo.clone(),
            id,
        }
    }

    /// Every job passed.
    fn passed(&self, id: u64) -> Said {
        Said::Answered(Answer {
            run: self.link(id),
            tests: None,
        })
    }

    /// The tests that the command names ended so.
    fn ended(&self, id: u64, passed: &[&str], failed: &[&str]) -> Said {
        let set = |tests: &[&str]| tests.iter().map(|&test| test.to_owned()).collect();
        Said::Answered(Answer {
            run: self.link(id),
            tests: Some(Results {
                passed: set(passed),
                failed: set(failed),
            }),
        })
    }
}

#[test]
fn a_commit_that_no_pull_request_has_is_unseen() {
    let mut case = Case::new();
    assert_eq!(case.said(WHOLE), Said::Unseen);
    // A push tests the commit's own files, not its merge into the base.
    case.run(10, RunEvent::Other, &[("ci", 1, Some(Conclusion::Success))]);
    // Another workflow says nothing of the tests.
    case.run(
        20,
        RunEvent::PullRequest,
        &[("labels", 1, Some(Conclusion::Success))],
    );
    assert_eq!(case.said(WHOLE), Said::Unseen);
}

/// Break: answer by the check, and a test that only one system has passes unseen.
#[test]
fn the_check_answers_a_run_that_names_no_test() {
    let mut case = Case::new();
    case.run(
        10,
        RunEvent::PullRequest,
        &[("ci", 1, Some(Conclusion::Success))],
    );
    assert_eq!(case.said(WHOLE), case.passed(10));
    assert!(matches!(case.said(WHOLE), Said::Answered(answer) if answer.passed()));
    assert_eq!(case.said(NAMED), Said::Silent(case.link(10)));
}

#[test]
fn a_named_test_has_its_answer_before_the_other_jobs_end() {
    let mut case = Case::new();
    let jobs = [
        ("Tests", 1, Some(Conclusion::Failure)),
        ("Lint", 1, None),
        ("ci", 1, None),
    ];
    case.run(10, RunEvent::PullRequest, &jobs);
    case.log(10, LOG);
    assert_eq!(
        case.said(NAMED),
        case.ended(
            10,
            &["engine::suite turns::first"],
            &["engine::suite turns::second"]
        )
    );
    assert_eq!(
        case.said("cargo test -p engine brakes"),
        case.ended(10, &["engine::suite brakes::first"], &[])
    );
    assert_eq!(
        case.said("cargo test -p engine wheels"),
        Said::Silent(case.link(10))
    );
    assert_eq!(case.said(WHOLE), Said::Going(case.link(10)));
    // Break: let an answer pass with a failed test in it, and a stand-in ends a red named run with success.
    assert!(matches!(case.said(NAMED), Said::Answered(answer) if !answer.passed()));
    assert!(
        matches!(case.said("cargo test -p engine brakes"), Said::Answered(answer) if answer.passed())
    );
}

/// Break: take the passed check for the answer before the log is read, and a mistyped name has passed.
#[test]
fn a_name_that_no_test_has_never_passed() {
    let mut case = Case::new();
    let passed = Some(Conclusion::Success);
    let jobs = [("Tests", 1, passed.clone()), ("ci", 1, passed)];
    case.run(10, RunEvent::PullRequest, &jobs);
    case.log(10, LOG);
    assert_eq!(
        case.said("cargo test -p engine brakes"),
        case.ended(10, &["engine::suite brakes::first"], &[])
    );
    assert_eq!(
        case.said("cargo test -p engine wheels"),
        Said::Silent(case.link(10))
    );
    assert_eq!(case.said(WHOLE), case.passed(10));
}

/// A job may run the tests of some crates alone. Breaks: let the check answer for a crate that the log does not list; let
/// a crate pass whose listed tests passed while the job failed.
#[test]
fn a_crate_s_tests_are_answered_by_the_log_that_lists_them() {
    let mut case = Case::new();
    let passed = Some(Conclusion::Success);
    let failed = Some(Conclusion::Failure);
    let log = "        PASS [   0.003s] (1/1) engine::suite turns::first\n";
    case.run(
        10,
        RunEvent::PullRequest,
        &[("Tests", 1, passed.clone()), ("ci", 1, passed)],
    );
    case.log(10, log);
    assert_eq!(
        case.said("cargo test -p engine"),
        case.ended(10, &["engine::suite turns::first"], &[])
    );
    assert_eq!(
        case.said("cargo test -p wheel"),
        Said::Silent(case.link(10))
    );

    case.run(
        20,
        RunEvent::PullRequest,
        &[("Tests", 1, failed.clone()), ("ci", 1, failed)],
    );
    case.log(20, log);
    let red = Said::Red {
        run: case.link(20),
        jobs: vec!["Tests".to_owned()],
    };
    assert_eq!(case.said("cargo test -p engine"), red);
}

#[test]
fn a_whole_run_hears_which_jobs_failed() {
    let mut case = Case::new();
    let failed = Some(Conclusion::Failure);
    let jobs = [
        ("Tests", 1, Some(Conclusion::Success)),
        ("Lint", 1, failed.clone()),
        ("ci", 1, failed),
    ];
    case.run(10, RunEvent::PullRequest, &jobs);
    let red = Said::Red {
        run: case.link(10),
        jobs: vec!["Lint".to_owned()],
    };
    assert_eq!(case.said(WHOLE), red);
}

#[test]
fn a_cancelled_run_gives_no_answer() {
    let mut case = Case::new();
    let cancelled = Some(Conclusion::Cancelled);
    case.run(
        10,
        RunEvent::PullRequest,
        &[("Tests", 1, cancelled.clone()), ("ci", 1, cancelled)],
    );
    assert_eq!(case.said(WHOLE), Said::Silent(case.link(10)));
    assert_eq!(case.said(NAMED), Said::Silent(case.link(10)));
}

#[test]
fn the_newest_run_and_the_last_attempt_count() {
    let mut case = Case::new();
    case.run(
        10,
        RunEvent::PullRequest,
        &[("ci", 1, Some(Conclusion::Success))],
    );
    let jobs = [("ci", 1, Some(Conclusion::Failure)), ("ci", 2, None)];
    case.run(20, RunEvent::PullRequest, &jobs);
    assert_eq!(case.said(WHOLE), Said::Going(case.link(20)));
}

/// Break: name every test, and a crate's hundreds fill the line.
#[test]
fn an_answer_names_the_first_tests_and_counts_the_rest() {
    let case = Case::new();
    let tests = ["engine a", "engine b", "engine c", "engine d", "engine e"];
    let Said::Answered(answer) = case.ended(10, &tests, &[]) else {
        panic!("no answer")
    };
    let link = case.link(10);
    let said = format!(
        "on GitHub, on Linux, with the commit merged into its base, these passed: engine a, engine b, engine c and 2 more: {link}"
    );
    assert_eq!(answer.to_string(), said);
}

/// The jobs of `macos.yml` that stand in for one another.
const FIRST: &str = "Tests on macOS";
const SECOND: &str = "Tests on macOS, second try";

impl Case {
    /// What the jobs on GitHub's Mac say of the tests that `command` picks.
    fn pushed(&self, command: &str) -> Said {
        let hosted: Hosted = toml::from_str(&format!(
            "starts = []\nbranch = \"macos/\"\njobs = [\"{FIRST}\", \"{SECOND}\"]"
        ))
        .expect("settings");
        let job = Job {
            repo: self.repo.clone(),
            commit: self.commit.clone(),
            shown: None,
            command: command.split_whitespace().map(str::to_owned).collect(),
            hosted: true,
        };
        Said::of_pushed(&hosted, &job, &self.github).expect("an answer")
    }
}

/// Breaks: read a pull request's jobs; take a commit without a run for one that passed; say "on Linux";
/// lose the count or the failed name on the way into the run's log.
#[test]
fn the_log_of_github_s_mac_says_how_the_picked_tests_ended() {
    let mut case = Case::new();
    assert_eq!(case.pushed(NAMED), Said::Unseen);
    case.run(7, RunEvent::Other, &[(FIRST, 1, Some(Conclusion::Failure))]);
    case.log(7, LOG);

    let Said::Answered(failed) = case.pushed(NAMED) else {
        panic!("{:?}", case.pushed(NAMED));
    };
    assert!(!failed.passed());
    let told = failed.ended().to_string();
    assert!(
        told.starts_with("these failed: ") && told.contains("turns::second"),
        "{told}"
    );

    let Said::Answered(answer) = case.pushed("cargo test --test suite brakes") else {
        panic!("the tests that failed are not picked");
    };
    assert!(answer.passed());
    let counted = |answer: &Answer| {
        let log = answer.tests.as_ref().expect("its tests").to_string();
        let log = JobLog(&log);
        (log.tests_run(&Runners::default()), log.failed_tests())
    };
    assert_eq!(counted(&answer), (Some(1), BTreeSet::new()));
    assert_eq!(
        counted(&failed),
        (Some(2), ["turns::second".to_owned()].into())
    );
    // A test that the log lacks did not pass.
    assert!(matches!(
        case.pushed("cargo test --test suite wings"),
        Said::Silent(_)
    ));
}

/// Breaks: take the first try's end for the answer, though it had no machine; or the word of the last one.
#[test]
fn a_try_without_a_machine_leaves_the_answer_to_the_next() {
    let mut case = Case::new();
    case.run(
        7,
        RunEvent::Other,
        &[(FIRST, 1, Some(Conclusion::Cancelled)), (SECOND, 1, None)],
    );
    let jobs = case.github.attempts.get_mut(&(REPO.to_owned(), 7));
    let [first, second] = &mut jobs.expect("the jobs")[..] else {
        panic!("two jobs");
    };
    (first.machine, second.machine) = (false, false);
    assert_eq!(case.pushed(NAMED), Said::Going(case.link(7)));

    // The first had a machine, so the second was skipped.
    let mut case = Case::new();
    case.run(
        7,
        RunEvent::Other,
        &[
            (FIRST, 1, Some(Conclusion::Failure)),
            (SECOND, 1, Some(Conclusion::Skipped)),
        ],
    );
    case.log(7, LOG);
    let jobs = case.github.attempts.get_mut(&(REPO.to_owned(), 7));
    jobs.expect("the jobs")[1].machine = false;
    assert!(matches!(case.pushed(NAMED), Said::Answered(_)));
}

/// Breaks: write for a commit that no run waits for; write of a run that goes on.
#[test]
fn the_end_of_a_workflow_run_wakes_the_run_that_pushed_its_commit() {
    let folder = tempfile::tempdir().expect("a folder");
    let runs = Runs::at(folder.path()).expect("the queue");
    let commit: Sha = COMMIT.parse().expect("a commit");
    let ended = |going| GitHubEvent {
        delivery: None,
        kind: Kind::WorkflowRun,
        repo: REPO.parse().expect("a repository"),
        number: None,
        head: Some(commit.clone()),
        outside: None,
        going,
        change: None,
        branch: None,
        workflow: Some("macos.yml".to_owned()),
        base: None,
    };
    runs.hear(&ended(false));
    assert!(!runs.github(&commit).exists());

    let news = runs.hears_of(&commit, 7).expect("the file");
    let told = || {
        std::fs::read_to_string(&news)
            .expect("its text")
            .lines()
            .skip(1)
            .count()
    };
    runs.hear(&ended(true));
    assert_eq!(told(), 0);
    runs.hear(&ended(false));
    assert_eq!(told(), 1);

    let in_days = |days: i64| {
        let now = Timestamp::now() + SignedDuration::from_hours(24 * days);
        runs.drop_unheard(now.into()).expect("the folder");
        news.exists()
    };
    assert!(in_days(6) && !in_days(8));
}
