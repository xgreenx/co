//! Workflow runs as Actions lists them: each row a run, and an answer of another shape an error.

use co_fixtures::github::{Answer, ScriptedGh};
use co_github::{ActionsRun, Conclusion, Gh, GitHub, GitHubError, JobAttempt};

fn sha() -> String {
    "a".repeat(40)
}

/// `Gh::head_runs` lists every run Actions made at a commit, on every page.
mod head_runs {
    use super::*;

    #[test]
    fn each_row_reads_as_a_run_with_its_event_and_id() {
        let row = format!(
            ".github/workflows/ci.yml\to/r\tt9\t{}\tcompleted\tsuccess\tpull_request\t47239864426\t2\n",
            sha()
        );
        let script = ScriptedGh::new(&[Answer::ok(row)]);
        let runs = Gh::new(script.path(), "git")
            .head_runs("o/r", &sha())
            .expect("the runs");
        let run = ActionsRun {
            path: ".github/workflows/ci.yml".into(),
            head_repo: "o/r".into(),
            head_branch: "t9".into(),
            head_sha: sha(),
            status: "completed".into(),
            conclusion: Some(Conclusion::Success),
            event: "pull_request".into(),
            id: 47_239_864_426,
            attempt: 2,
        };
        assert_eq!(runs, vec![run]);
        let argv = &script.calls()[0];
        assert!(argv.contains(&"--paginate".to_owned()));
        assert!(argv.contains(&format!("repos/o/r/actions/runs?head_sha={}&per_page=100", sha())));
        let jq = &argv[argv.iter().position(|a| a == "--jq").expect("--jq") + 1];
        assert!(
            jq.contains(
                r#"[.path, .head_repository.full_name, .head_branch, .head_sha, .status, .conclusion // "", .event, .id, .run_attempt] | @tsv"#
            ),
            "the fields in the order the row is read"
        );
    }

    #[test]
    fn a_row_of_another_shape_raises() {
        let script = ScriptedGh::new(&[Answer::ok("ci.yml\tpull_request\n")]);
        let runs = Gh::new(script.path(), "git").head_runs("o/r", &sha());
        assert!(matches!(runs, Err(GitHubError::Shape { .. })));
    }
}

/// The jobs of a run and the steps of a job, whose reader learns why GitHub gave none.
mod jobs {
    use super::*;

    #[test]
    fn a_read_github_refuses_keeps_its_words() {
        let refused = || Answer {
            stdout: String::new(),
            stderr: "gh: HTTP 502".into(),
            code: 1,
            hang: None,
        };
        let script = ScriptedGh::new(&[refused(), refused()]);
        let gh = Gh::new(script.path(), "git");
        let jobs = gh.run_jobs("o/r", 5).map(|_| ());
        let steps = gh.job_steps("o/r", 6).map(|_| ());
        for read in [jobs, steps] {
            assert!(
                matches!(&read, Err(GitHubError::Failed { stderr, .. }) if stderr == "gh: HTTP 502"),
                "{read:?}"
            );
        }
    }

    #[test]
    fn an_attempt_says_whether_it_had_a_machine_and_how_it_ended() {
        let script = ScriptedGh::new(&[Answer::ok(
            "1\t1000006300\tfailure\tTests on macOS\n2\t0\tcancelled\tTests on macOS\n3\t0\t\tTests on macOS\n",
        )]);
        let attempts = Gh::new(script.path(), "git")
            .job_attempts("o/r", 5)
            .expect("the attempts");
        let attempt = |attempt, machine, conclusion| JobAttempt {
            name: "Tests on macOS".into(),
            attempt,
            machine,
            conclusion,
        };
        assert_eq!(
            attempts,
            [
                attempt(1, true, Some(Conclusion::Failure)),
                attempt(2, false, Some(Conclusion::Cancelled)),
                attempt(3, false, None),
            ]
        );
        let argv = &script.calls()[0];
        assert!(argv.contains(&"repos/o/r/actions/runs/5/jobs?filter=all&per_page=100".to_owned()));
        assert!(argv.contains(&"--paginate".to_owned()));
    }

    #[test]
    fn a_job_of_another_shape_and_two_steps_of_one_name_fail() {
        let script = ScriptedGh::new(&[
            Answer::ok("5\tcompleted\n"),
            Answer::ok("Build\tsuccess\nBuild\tfailure\n"),
        ]);
        let gh = Gh::new(script.path(), "git");
        let jobs = gh.run_jobs("o/r", 5);
        assert!(matches!(jobs, Err(GitHubError::Shape { .. })), "{jobs:?}");
        let steps = gh.job_steps("o/r", 6);
        assert!(matches!(steps, Err(GitHubError::Shape { .. })), "{steps:?}");
    }
}

/// A number GitHub prints past its field's range is an answer of the wrong shape, never 0 or a made-up attempt 1.
/// Break: each reader's `parse().unwrap_or_default()`, and `unwrap_or(1)` for an attempt.
mod numbers {
    use super::*;

    /// 21 digits, past a `u64`.
    const PAST: &str = "123456789012345678901";
    const STARTED: &str = "2026-12-18T10:00:00Z";

    #[test]
    fn a_run_id_or_attempt_past_its_range_fails_the_head_runs() {
        for (id, attempt) in [(PAST, "1"), ("5", PAST)] {
            let row = format!(
                ".github/workflows/ci.yml\to/r\tt9\t{}\tcompleted\tsuccess\tpull_request\t{id}\t{attempt}\n",
                sha()
            );
            let script = ScriptedGh::new(&[Answer::ok(row)]);
            let runs = Gh::new(script.path(), "git").head_runs("o/r", &sha());
            assert!(matches!(runs, Err(GitHubError::Shape { .. })), "{runs:?}");
        }
    }

    #[test]
    fn a_run_id_or_attempt_past_its_range_fails_the_runs_and_a_whole_one_reads() {
        let row = |id: &str, attempt: &str| {
            format!("{id}\thttps://github.com/o/r/actions/runs/5\t{STARTED}\tsuccess\t{attempt}\n")
        };
        let runs = |answer: String| {
            let script = ScriptedGh::new(&[Answer::ok(answer)]);
            Gh::new(script.path(), "git").runs("o/r", "ci.yml", "push", None)
        };
        for answer in [row(PAST, "2"), row("5", PAST)] {
            let read = runs(answer);
            assert!(matches!(read, Err(GitHubError::Shape { .. })), "{read:?}");
        }
        let read = runs(row("5", "2")).expect("the runs");
        assert_eq!((read[0].id, read[0].attempt), (5, 2));
    }
}
