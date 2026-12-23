//! Workflow runs as Actions lists them: each row a run, and an answer of another shape an error.

use co_fixtures::github::{Answer, ScriptedGh};
use co_github::{ActionsRun, Conclusion, GitHub, GitHubError, JobAttempt, RunEvent, RunStatus};

use crate::{repo, sha};

const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// GitHub's page of one run, `id` at its `attempt`, of the branch `t9`.
fn listed(id: &str, attempt: &str) -> String {
    format!(
        r#"{{"total_count": 1, "workflow_runs": [{{"id": {id}, "html_url": "https://github.com/o/r/actions/runs/5", "path": ".github/workflows/ci.yml", "head_repository": {{"full_name": "O/r"}}, "head_branch": "t9", "head_sha": "{}", "event": "pull_request", "status": "completed", "conclusion": "success", "run_attempt": {attempt}, "run_started_at": "2026-12-18T10:00:00Z"}}]}}"#,
        sha(HEAD)
    )
}

/// `Gh::head_runs` lists every run Actions made at a commit, on every page.
mod head_runs {
    use super::*;

    #[test]
    fn each_row_reads_as_a_run_with_its_event_and_id() {
        let script = ScriptedGh::new(&[Answer::ok(listed("47239864426", "2"))]);
        let runs = script.gh().head_runs(&repo("o/r"), &sha(HEAD)).expect("the runs");
        let run = ActionsRun {
            path: ".github/workflows/ci.yml".into(),
            head_repo: "o/r".into(),
            head_branch: "t9".into(),
            head_sha: sha(HEAD),
            status: RunStatus::Completed,
            conclusion: Some(Conclusion::Success),
            event: RunEvent::PullRequest,
            id: 47_239_864_426,
            attempt: 2,
        };
        assert_eq!(runs, vec![run]);
        let argv = &script.calls()[0];
        assert!(argv.contains(&"--paginate".to_owned()));
        assert!(argv.contains(&format!("repos/o/r/actions/runs?head_sha={}&per_page=100", sha(HEAD))));
    }

    /// Break: refuse a status or an event the crate does not name.
    #[test]
    fn a_run_that_waits_keeps_githubs_word_for_it() {
        let answer = listed("5", "1").replace("pull_request", "merge_group").replace(
            r#""completed", "conclusion": "success""#,
            r#""waiting", "conclusion": null"#,
        );
        let script = ScriptedGh::new(&[Answer::ok(answer)]);
        let runs = script.gh().head_runs(&repo("o/r"), &sha(HEAD)).expect("the runs");
        let [run] = runs.as_slice() else {
            panic!("one run: {runs:?}")
        };
        assert_eq!(run.event, RunEvent::Other);
        assert!(!run.completed());
        assert_eq!(run.state(), "waiting");
    }

    #[test]
    fn an_answer_of_another_shape_raises() {
        for answer in ["", "[]", r#"{"total_count": 1}"#, r#"{"workflow_runs": [{"id": 5}]}"#] {
            let script = ScriptedGh::new(&[Answer::ok(answer)]);
            let runs = script.gh().head_runs(&repo("o/r"), &sha(HEAD));
            assert!(matches!(runs, Err(GitHubError::Shape { .. })), "{answer}: {runs:?}");
        }
    }

    /// `gh` prints an object's pages one after the other. Break: the answer read as one page.
    #[test]
    fn the_runs_of_every_page_are_read() {
        let pages = listed("5", "1") + &listed("6", "1");
        let script = ScriptedGh::new(&[Answer::ok(pages)]);
        let runs = script.gh().head_runs(&repo("o/r"), &sha(HEAD)).expect("the runs");
        assert_eq!(runs.iter().map(|run| run.id).collect::<Vec<_>>(), [5, 6]);
    }

    /// GitHub names no repository once a fork is gone, no branch for a run of none, and no conclusion before the end.
    #[test]
    fn a_running_run_of_a_fork_that_is_gone_is_read() {
        let answer = listed("5", "1")
            .replace(r#"{"full_name": "O/r"}"#, "null")
            .replace(r#""t9""#, "null")
            .replace(r#""completed""#, r#""in_progress""#)
            .replace(r#""success""#, "null");
        let script = ScriptedGh::new(&[Answer::ok(answer)]);
        let runs = script.gh().head_runs(&repo("o/r"), &sha(HEAD)).expect("the runs");
        let run = &runs[0];
        assert_eq!((run.head_repo.as_str(), run.head_branch.as_str()), ("", ""));
        assert_eq!((run.conclusion.clone(), run.completed()), (None, false));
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
        let gh = script.gh();
        let jobs = gh.run_jobs(&repo("o/r"), 5).map(|_| ());
        let steps = gh.job_steps(&repo("o/r"), 6).map(|_| ());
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
            r#"{"jobs": [
                {"id": 11, "name": "Tests on macOS", "status": "completed", "conclusion": "failure", "run_attempt": 1, "runner_id": 1000006300},
                {"id": 12, "name": "Tests on macOS", "status": "completed", "conclusion": "cancelled", "run_attempt": 2, "runner_id": 0},
                {"id": 13, "name": "Tests on macOS", "status": "queued", "conclusion": null, "run_attempt": 3, "runner_id": null}
            ]}"#,
        )]);
        let attempts = script.gh().job_attempts(&repo("o/r"), 5).expect("the attempts");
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
            Answer::ok(r#"{"jobs": [{"id": 5, "status": "completed"}]}"#),
            Answer::ok(
                r#"{"id": 6, "name": "Tests", "status": "completed", "conclusion": "failure", "run_attempt": 1, "steps": [
                    {"name": "Build", "conclusion": "success"}, {"name": "Build", "conclusion": "failure"}]}"#,
            ),
        ]);
        let gh = script.gh();
        let jobs = gh.run_jobs(&repo("o/r"), 5);
        assert!(matches!(jobs, Err(GitHubError::Shape { .. })), "{jobs:?}");
        let steps = gh.job_steps(&repo("o/r"), 6);
        assert!(matches!(steps, Err(GitHubError::Shape { .. })), "{steps:?}");
    }
}

/// A number GitHub prints past its field's range is an answer of the wrong shape, never 0 or a made-up attempt 1.
/// Break: each reader's `parse().unwrap_or_default()`, and `unwrap_or(1)` for an attempt.
mod numbers {
    use super::*;

    /// 21 digits, past a `u64`.
    const PAST: &str = "123456789012345678901";

    #[test]
    fn a_run_id_or_attempt_past_its_range_fails_the_head_runs() {
        for (id, attempt) in [(PAST, "1"), ("5", PAST)] {
            let script = ScriptedGh::new(&[Answer::ok(listed(id, attempt))]);
            let runs = script.gh().head_runs(&repo("o/r"), &sha(HEAD));
            assert!(matches!(runs, Err(GitHubError::Shape { .. })), "{runs:?}");
        }
    }

    #[test]
    fn a_run_id_or_attempt_past_its_range_fails_the_runs_and_a_whole_one_reads() {
        let runs = |answer: String| {
            let script = ScriptedGh::new(&[Answer::ok(answer)]);
            script.gh().runs(&repo("o/r"), "ci.yml", "push", None)
        };
        for answer in [listed(PAST, "2"), listed("5", PAST)] {
            let read = runs(answer);
            assert!(matches!(read, Err(GitHubError::Shape { .. })), "{read:?}");
        }
        let read = runs(listed("5", "2")).expect("the runs");
        assert_eq!((read[0].id, read[0].attempt), (5, 2));
    }
}
