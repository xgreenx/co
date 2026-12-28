//! What GitHub's jobs say of a command that the machine's queue was asked for.

use std::{
    collections::BTreeSet,
    fs,
};

use co_core::{
    Build,
    Repo,
    RunRef,
    Sha,
};
use co_fixtures::github::{
    self,
    FakeGitHub,
    ScriptedGh,
};
use co_github::{
    ActionsRun,
    Conclusion,
    JobAttempt,
    RunEvent,
    RunStatus,
};
use co_run::{
    Ci,
    Host,
    Hosted,
    Lanes,
    Runs,
};
use co_watch::{
    runners::Runners,
    runqueue::{
        Answer,
        Asked,
        HeadJobs,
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
use tempfile::TempDir;

pub(crate) const REPO: &str = "ada/engine";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
pub(crate) const NAMED: &str = "cargo test -p engine turns";
const WHOLE: &str = "cargo test";
/// The end of a tests job's log, as `cargo nextest` writes it.
pub(crate) const LOG: &str = "\
2026-12-17T10:00:00.0000000Z         PASS [   0.003s] (1/3) engine::suite turns::first
2026-12-17T10:00:00.1000000Z         FAIL [   0.004s] (2/3) engine::suite turns::second
2026-12-17T10:00:00.2000000Z         PASS [   0.002s] (3/3) engine::suite brakes::first
";

/// GitHub with the runs of one commit.
pub(crate) struct Case {
    pub(crate) github: FakeGitHub,
    pub(crate) repo: Repo,
    pub(crate) commit: Sha,
    folder: TempDir,
}

impl Case {
    pub(crate) fn new() -> Case {
        Case {
            github: FakeGitHub::default(),
            repo: REPO.parse().expect("a repository"),
            commit: COMMIT.parse().expect("a commit"),
            folder: TempDir::new().expect("a folder"),
        }
    }

    fn runs(&self) -> Runs {
        Runs::at(self.folder.path()).expect("the queue's folder")
    }

    /// One more workflow run of the commit, with each job's name, attempt and conclusion; the jobs' ids are the run's
    /// own and those after it.
    pub(crate) fn run(
        &mut self,
        id: u64,
        event: RunEvent,
        jobs: &[(&str, u64, Option<Conclusion>)],
    ) {
        let runs = self
            .github
            .head_runs_at
            .entry((REPO.to_owned(), self.commit.to_string()))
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

    pub(crate) fn log(&mut self, job: u64, text: &str) {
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
            command: &command,
            runs: &self.runs(),
        };
        let jobs =
            HeadJobs::of(&self.github, &self.repo, &self.commit).expect("the jobs");
        asked.said(&jobs, &self.github).expect("an answer")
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

/// Breaks: take a job that ran out of its time for one that somebody stopped; or let its log, which ends early, answer for
/// tests by name.
#[test]
fn a_job_that_ran_out_of_its_time_is_red_for_a_whole_run_alone() {
    let mut case = Case::new();
    let (passed, cut_off) = (Some(Conclusion::Success), Some(Conclusion::TimedOut));
    let failed = Some(Conclusion::Failure);
    let jobs = [
        ("Tests", 1, passed),
        ("Lint", 1, cut_off.clone()),
        ("ci", 1, failed.clone()),
    ];
    case.run(10, RunEvent::PullRequest, &jobs);
    let red = |case: &Case, run: u64, job: &str| Said::Red {
        run: case.link(run),
        jobs: vec![job.to_owned()],
    };
    assert_eq!(case.said(WHOLE), red(&case, 10, "Lint"));

    let mut case = Case::new();
    let jobs = [("Tests", 1, cut_off), ("ci", 1, failed)];
    case.run(20, RunEvent::PullRequest, &jobs);
    case.log(
        20,
        "    PASS [   0.003s] (1/2) engine::suite turns::first\n",
    );
    assert_eq!(case.said("cargo test -p engine"), red(&case, 20, "Tests"));
    assert_eq!(case.said(NAMED), Said::Silent(case.link(20)));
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

/// Each run is asked at once. Break: have one that GitHub does not tell of take the answer of a newer one.
#[test]
fn an_older_run_that_does_not_read_costs_no_answer() {
    let mut case = Case::new();
    let passed = [("ci", 1, Some(Conclusion::Success))];
    case.run(10, RunEvent::PullRequest, &passed);
    case.run(20, RunEvent::PullRequest, &passed);
    case.github.attempts.remove(&(REPO.to_owned(), 10));
    assert_eq!(case.said(WHOLE), case.passed(20));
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
pub(crate) const FIRST: &str = "Tests on macOS";
const SECOND: &str = "Tests on macOS, second try";

impl Case {
    /// What the jobs on GitHub's Mac say of the tests that `command` picks.
    fn pushed(&self, command: &str) -> Said {
        let hosted: Hosted = toml::from_str(&format!(
            "starts = []\nbranch = \"macos/\"\njobs = [\"{FIRST}\", \"{SECOND}\"]"
        ))
        .expect("settings");
        let command: Vec<String> =
            command.split_whitespace().map(str::to_owned).collect();
        let of = (&self.repo, &self.commit);
        Said::of_pushed(&hosted, of, &command, &self.github).expect("an answer")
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

/// The second try as GitHub names it once it runs: with the values of its matrix, cut to a hundred characters.
const SECOND_RUNS: &str =
    "Tests on macOS, second try (Tests on macOS, macos, macos-15, universal-apple-...";

/// Breaks: know a job by its bare name alone, or take the second try for the first, whose name it begins with.
#[test]
fn a_try_that_runs_is_known_though_github_adds_its_matrix() {
    let ended = |second: Option<Conclusion>, machine: bool| {
        let mut case = Case::new();
        let jobs = [
            (FIRST, 1, Some(Conclusion::Cancelled)),
            (SECOND_RUNS, 1, second),
        ];
        case.run(7, RunEvent::Other, &jobs);
        case.log(8, LOG);
        let jobs = case.github.attempts.get_mut(&(REPO.to_owned(), 7));
        let [first, second] = &mut jobs.expect("the jobs")[..] else {
            panic!("two jobs");
        };
        (first.machine, second.machine) = (false, machine);
        case.pushed("cargo test --test suite brakes")
    };
    let passed = ended(Some(Conclusion::Success), true);
    assert!(
        matches!(&passed, Said::Answered(answer) if answer.passed()),
        "{passed:?}"
    );
    let link = Case::new().link(7);
    assert_eq!(ended(None, true), Said::Going(link.clone()));
    assert_eq!(ended(None, false), Said::Going(link));
}

/// Breaks: end the run as soon as no job of it is under way, though GitHub has not listed the next try yet.
#[test]
fn a_run_has_no_result_only_once_github_s_run_has_ended() {
    let mut case = Case::new();
    let jobs = [(FIRST, 1, Some(Conclusion::Cancelled))];
    case.run(7, RunEvent::Other, &jobs);
    let attempts = case.github.attempts.get_mut(&(REPO.to_owned(), 7));
    attempts.expect("the jobs")[0].machine = false;
    assert_eq!(case.pushed(NAMED), Said::Silent(case.link(7)));

    let at = (REPO.to_owned(), case.commit.to_string());
    let runs = case.github.head_runs_at.get_mut(&at);
    runs.expect("the run")[0].status = RunStatus::InProgress;
    assert_eq!(case.pushed(NAMED), Said::Going(case.link(7)));
}

/// Breaks: read the first part's log alone; answer while a part runs or before it is there; or let a part that ended
/// without a pass count.
#[test]
fn tests_that_several_jobs_share_are_read_from_all_of_them() {
    let (passed, failed) = (Some(Conclusion::Success), Some(Conclusion::Failure));
    let shared = |ends: [Option<Conclusion>; 2]| {
        let mut case = Case::new();
        let [first, second] = ends;
        let jobs = [("Tests, 1 of 2", 1, first), ("Tests, 2 of 2", 1, second)];
        case.run(10, RunEvent::PullRequest, &jobs);
        case.log(
            10,
            "    PASS [   0.003s] (1/1) engine::suite turns::first\n",
        );
        case.log(
            11,
            "    FAIL [   0.003s] (1/1) engine::suite turns::second\n",
        );
        case
    };
    let case = shared([passed.clone(), failed]);
    let (first, second) = ("engine::suite turns::first", "engine::suite turns::second");
    assert_eq!(case.said(NAMED), case.ended(10, &[first], &[second]));
    let case = shared([passed.clone(), None]);
    assert_eq!(case.said(NAMED), Said::Going(case.link(10)));
    let case = shared([passed.clone(), Some(Conclusion::Cancelled)]);
    assert_eq!(case.said(NAMED), Said::Silent(case.link(10)));

    let mut case = Case::new();
    let jobs = [("Tests, 1 of 2", 1, passed.clone()), ("ci", 1, passed)];
    case.run(10, RunEvent::PullRequest, &jobs);
    case.log(10, LOG);
    assert_eq!(case.said(NAMED), Said::Silent(case.link(10)));
}

/// What GitHub said on 26 December 2026 of a commit whose tests three jobs shared: its workflow runs, the jobs of the first
/// two, cut to the fields that are read, and of each log the lines of a few tests as they came.
const PARTS: [&str; 6] = [
    include_str!("parts/runs.json"),
    include_str!("parts/joined.json"),
    include_str!("parts/ci.json"),
    include_str!("parts/1.log"),
    include_str!("parts/2.log"),
    include_str!("parts/3.log"),
];

/// Breaks: ask GitHub again for the log of an ended job; keep one that GitHub told only in part, where a second test that
/// failed is missing; or keep any for ever.
#[test]
fn the_log_of_an_ended_job_is_asked_for_once() {
    let mut case = Case::new();
    let failed = Some(Conclusion::Failure);
    case.run(10, RunEvent::PullRequest, &[("Tests", 1, failed)]);
    let asked = |case: &Case| {
        let calls = case.github.take_calls();
        calls.get("job_log").map_or(0, |logs| logs.calls)
    };
    let (first, _) = LOG.split_once('\n').expect("a line");
    case.log(10, first);
    assert!(matches!(case.said(NAMED), Said::Answered(answer) if answer.passed()));
    assert_eq!(case.runs().job_log(10).expect("reads"), None, "a part");

    case.log(
        10,
        &format!("{LOG}2026-12-17T10:00:01.0000000Z Cleaning up orphan processes\n"),
    );
    for asks in [2, 0] {
        assert!(matches!(case.said(NAMED), Said::Answered(answer) if !answer.passed()));
        assert_eq!(asked(&case), asks);
    }
    let brakes = case.said("cargo test -p engine brakes");
    assert!(matches!(brakes, Said::Answered(answer) if answer.passed()));
    assert_eq!(asked(&case), 0, "it is kept, for each test of it");

    let now = Timestamp::now();
    let sooner = now + SignedDuration::from_hours(23);
    case.runs().drop_unheard(sooner.into()).expect("the folder");
    assert!(case.runs().job_log(10).expect("reads").is_some());
    let later = now + SignedDuration::from_hours(25);
    case.runs().drop_unheard(later.into()).expect("the folder");
    assert_eq!(case.runs().job_log(10).expect("reads"), None);
}

/// Breaks: look for the parts by another name than GitHub gives them; or read a line of their logs otherwise than it is.
#[test]
fn three_jobs_of_github_answer_for_a_whole_run() {
    let build = tempfile::tempdir().expect("a folder");
    let settings = "programs = [\"cargo test\"]\n[leaves]\nprograms = [\"cargo test\"]\nunseen = []\nthreads = 4\n\
                    [leaves.whole.\"xgreenx/co\"]\nbranch = \"linux/\"\ntests = \"Tests on Linux\"\n";
    fs::write(build.path().join("lanes.toml"), settings).expect("the settings");
    let lanes = Lanes::of(&Build::at(build.path())).expect("the settings");
    let repo: Repo = "xgreenx/co".parse().expect("a repository");
    let commit: Sha = "f77ad504d8f051647a0d212bae114783dab2a4ec"
        .parse()
        .expect("a commit");
    let whole = lanes.leaving().and_then(|leaves| leaves.whole(&repo));
    let command = ["cargo", "test", "--workspace"].map(str::to_owned);
    let script = ScriptedGh::new(&PARTS.map(github::Answer::ok));
    let said = Said::of_whole(
        whole.expect("its machines"),
        (&repo, &commit),
        &command,
        &script.gh(),
    )
    .expect("an answer");
    let Said::Answered(Answer {
        run,
        tests: Some(tests),
    }) = &said
    else {
        panic!("{said:?}");
    };
    assert_eq!(run.id, 52014817701);
    let passed = [
        "co-adapters::adapters antigravity::a_line_that_is_no_json_is_unread_and_a_blank_one_ignored",
        "co-adapters::adapters antigravity::a_new_conversation_reads_the_prompt_as_one_stream_json_line",
        "co-adapters::adapters antigravity::a_turn_names_its_conversation_first_and_ends_as_its_result_says",
        "co-review::review change::a_step_shows_a_line_the_merge_commit_added",
        "co-review::review change::no_attribute_of_the_clone_hides_a_file_s_text",
        "co-review::review change::the_tree_diff_holds_each_changed_file",
    ];
    assert_eq!(tests.passed, passed.map(str::to_owned).into());
    assert!(tests.failed.is_empty(), "{tests:?}");
    let end = said.ends(Host::Linux).expect("an end");
    assert!(end.passed, "{}", end.says);
}
