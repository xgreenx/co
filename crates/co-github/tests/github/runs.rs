//! Workflow runs as Actions lists them: each row a run, and an answer of another shape an error.

use std::convert::Infallible;

use co_fixtures::github::{
    Answer,
    ScriptedGh,
};
use co_github::{
    ActionsRun,
    BranchChecks,
    Conclusion,
    Cut,
    Ended,
    Gate,
    GitHub,
    GitHubError,
    Headline,
    JobAttempt,
    Landed,
    LastCheck,
    OpenPull,
    RunEvent,
    RunStand,
    RunStatus,
    Tested,
    WorkflowRun,
};

use crate::{
    repo,
    sha,
};

const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// GitHub's page of one [`run`].
fn listed(id: &str, attempt: &str) -> String {
    format!(
        r#"{{"total_count": 1, "workflow_runs": [{}]}}"#,
        run(id, attempt)
    )
}

/// GitHub's run `id` at its `attempt`, of the branch `t9`.
fn run(id: &str, attempt: &str) -> String {
    format!(
        r#"{{"id": {id}, "html_url": "https://github.com/o/r/actions/runs/5", "path": ".github/workflows/ci.yml", "head_repository": {{"full_name": "O/r"}}, "head_branch": "t9", "head_sha": "{}", "event": "pull_request", "status": "completed", "conclusion": "success", "run_attempt": {attempt}, "run_started_at": "2026-12-18T10:00:00Z", "updated_at": "2026-12-18T10:00:00Z"}}"#,
        sha(HEAD)
    )
}

/// Break: ask for the workflow's list, or leave out when GitHub changed the run last.
#[test]
fn a_run_reads_alone_by_its_link() {
    let answer = run("5", "2").replace(
        r#""updated_at": "2026-12-18T10:00:00Z""#,
        r#""updated_at": "2026-12-18T10:07:00Z""#,
    );
    let script = ScriptedGh::new(&[Answer::ok(answer)]);
    let link = "https://github.com/o/r/actions/runs/5"
        .parse()
        .expect("a run");
    let run = script.gh().workflow_run(&link, "ci.yml").expect("the run");
    let seen = (run.id, run.attempt, run.workflow.as_str(), run.conclusion);
    assert_eq!(seen, (5, 2, "ci.yml", Some(Conclusion::Success)));
    assert_eq!(run.changed.to_string(), "2026-12-18T10:07:00+00:00");
    assert!(script.calls()[0].contains(&"repos/o/r/actions/runs/5".to_owned()));
}

/// A page of runs, each by its number, commit, event and branch.
fn page(runs: &[(&str, &str, &str, &str)]) -> Answer {
    let runs = runs.iter().map(|(id, commit, event, branch)| {
        run(id, "1")
            .replace(HEAD, &commit.repeat(40))
            .replace("pull_request", event)
            .replace(r#""t9""#, &format!("{branch:?}"))
    });
    let runs: Vec<String> = runs.collect();
    Answer::ok(format!(r#"{{"workflow_runs": [{}]}}"#, runs.join(",")))
}

/// Main holds `d`, `c` and `b`, the newest first; `a` lies further back, and the group of `e` was taken out of the queue. The
/// nightly of `c` began after the queue's run of `d`. Breaks: order them by their ids alone; count the group that never
/// came, or that of another branch; or leave out the nightly of `a`, which GitHub itself calls a run of main.
#[test]
fn the_runs_of_a_main_branch_stand_in_the_order_of_its_commits() {
    let group = |base: &str, n: u8| format!("gh-readonly-queue/{base}/pr-{n}-0abc");
    let (own, other) = (group("main", 7), group("main/old", 8));
    let script = ScriptedGh::new(&[
        page(&[("2", "b", "push", "main")]),
        page(&[
            ("9", "c", "schedule", "main"),
            ("1", "a", "schedule", "main"),
        ]),
        page(&[
            ("8", "e", "merge_group", &own),
            ("6", "d", "merge_group", &other),
            ("5", "d", "merge_group", &own),
        ]),
        Answer::ok(include_str!("fixtures/merged.json")),
    ]);
    let runs = script.gh().main_runs(&repo("o/r"), "ci.yml", "main");
    let runs = runs.expect("the runs");
    let ids: Vec<u64> = runs.iter().map(|run| run.id).collect();
    assert_eq!(ids, [5, 9, 2, 1]);
    assert_eq!(runs[1].event, RunEvent::Schedule);
    let asked: Vec<String> = script.calls().iter().map(|argv| argv.concat()).collect();
    for (asked, part) in asked.iter().zip([
        "event=push&branch=main",
        "event=schedule&branch=main",
        "event=merge_group&per_page=100",
        "refs/heads/main",
    ]) {
        assert!(asked.contains(part), "{asked}");
    }
}

/// Both answers are GitHub's own of 29 December 2026, for a public repository with a merge queue, cut to a few runs and
/// commits, with other names and commits in them. Five groups came to the branch, and the one that failed did not. Break: look
/// for the groups under another name than GitHub gives their branches.
#[test]
fn the_runs_of_a_merge_queue_read_as_github_gives_them() {
    let script = ScriptedGh::new(&[
        page(&[]),
        page(&[]),
        Answer::ok(include_str!("fixtures/queue-runs.json")),
        Answer::ok(include_str!("fixtures/queue-commits.json")),
    ]);
    let runs = script.gh().main_runs(&repo("o/r"), "main.yml", "main");
    let runs = runs.expect("the runs");
    let ids: Vec<u64> = runs.iter().map(|run| run.id).collect();
    assert_eq!(ids, [500, 499, 498, 497, 496]);
}

/// Break: read the branch's commits for them too.
#[test]
fn a_main_branch_with_runs_of_pushes_alone_costs_no_read_of_its_commits() {
    let pushes = [("2", "b", "push", "main"), ("3", "c", "push", "main")];
    let script = ScriptedGh::new(&[page(&pushes), page(&[]), page(&[])]);
    let runs = script.gh().main_runs(&repo("o/r"), "ci.yml", "main");
    let runs = runs.expect("the runs");
    let ids: Vec<u64> = runs.iter().map(|run| run.id).collect();
    assert_eq!(ids, [3, 2]);
    assert_eq!(script.calls().len(), 3);
}

/// `Gh::run_stand` tells whether a run waits for a person, who answered, and how it ended.
mod run_stand {
    use super::*;

    const ANSWERS: &str = r#"[{"state": "approved", "user": {"login": "ada", "type": "User"}, "environments": [{"name": "site"}]}, {"state": "rejected", "user": {"login": "bo", "type": "User"}, "environments": []}]"#;

    /// Break: read `status` for the wait, and a run whose second approval is due reads as let go.
    #[test]
    fn a_run_waits_while_a_deployment_is_pending() {
        for (pending, waits) in [
            (r#"[{"environment": {"name": "npm"}}]"#, true),
            ("[]", false),
        ] {
            let going = run("5", "1").replace(
                r#""completed", "conclusion": "success""#,
                r#""waiting", "conclusion": null"#,
            );
            let answers = [going.as_str(), pending, ANSWERS];
            let script = ScriptedGh::new(&answers.map(Answer::ok));
            let link = "https://github.com/o/r/actions/runs/5"
                .parse()
                .expect("a run");
            let stand = RunStand {
                waits,
                approved: vec!["ada".to_owned()],
                rejected: vec!["bo".to_owned()],
                ended: None,
            };
            assert_eq!(script.gh().run_stand(&link).expect("the run"), stand);
            let asked: Vec<String> =
                script.calls().iter().map(|argv| argv.concat()).collect();
            for (asked, route) in asked.iter().zip([
                "runs/5",
                "runs/5/pending_deployments",
                "runs/5/approvals",
            ]) {
                assert!(
                    asked.contains(&format!("repos/o/r/actions/{route}")),
                    "{asked}"
                );
            }
        }
    }

    /// Break: ask an ended run what is pending.
    #[test]
    fn an_ended_run_waits_for_nobody() {
        let ended = run("5", "1");
        let answers = [ended.as_str(), "[]"];
        let script = ScriptedGh::new(&answers.map(Answer::ok));
        let link = "https://github.com/o/r/actions/runs/5"
            .parse()
            .expect("a run");
        let stand = RunStand {
            ended: Some(Conclusion::Success),
            ..RunStand::default()
        };
        assert_eq!(script.gh().run_stand(&link).expect("the run"), stand);
    }
}

/// `Gh::head_runs` lists every run Actions made at a commit, on every page.
mod head_runs {
    use super::*;

    #[test]
    fn each_row_reads_as_a_run_with_its_event_and_id() {
        let script = ScriptedGh::new(&[Answer::ok(listed("47239864426", "2"))]);
        let runs = script
            .gh()
            .head_runs(&repo("o/r"), &sha(HEAD))
            .expect("the runs");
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
        assert!(argv.contains(&format!(
            "repos/o/r/actions/runs?head_sha={}&per_page=100",
            sha(HEAD)
        )));
    }

    /// Break: refuse a status or an event the crate does not name.
    #[test]
    fn a_run_that_waits_keeps_githubs_word_for_it() {
        let answer = listed("5", "1")
            .replace("pull_request", "merge_group")
            .replace(
                r#""completed", "conclusion": "success""#,
                r#""waiting", "conclusion": null"#,
            );
        let script = ScriptedGh::new(&[Answer::ok(answer)]);
        let runs = script
            .gh()
            .head_runs(&repo("o/r"), &sha(HEAD))
            .expect("the runs");
        let [run] = runs.as_slice() else {
            panic!("one run: {runs:?}")
        };
        assert_eq!(run.event, RunEvent::Other);
        assert!(!run.completed());
        assert_eq!(run.state(), "waiting");
    }

    #[test]
    fn an_answer_of_another_shape_raises() {
        for answer in [
            "",
            "[]",
            r#"{"total_count": 1}"#,
            r#"{"workflow_runs": [{"id": 5}]}"#,
        ] {
            let script = ScriptedGh::new(&[Answer::ok(answer)]);
            let runs = script.gh().head_runs(&repo("o/r"), &sha(HEAD));
            assert!(
                matches!(runs, Err(GitHubError::Shape { .. })),
                "{answer}: {runs:?}"
            );
        }
    }

    /// `gh` prints an object's pages one after the other. Break: the answer read as one page.
    #[test]
    fn the_runs_of_every_page_are_read() {
        let pages = listed("5", "1") + &listed("6", "1");
        let script = ScriptedGh::new(&[Answer::ok(pages)]);
        let runs = script
            .gh()
            .head_runs(&repo("o/r"), &sha(HEAD))
            .expect("the runs");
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
        let runs = script
            .gh()
            .head_runs(&repo("o/r"), &sha(HEAD))
            .expect("the runs");
        let run = &runs[0];
        assert_eq!((run.head_repo.as_str(), run.head_branch.as_str()), ("", ""));
        assert_eq!((run.conclusion.clone(), run.completed()), (None, false));
    }
}

/// The jobs of a run, whose reader learns why GitHub gave none.
mod jobs {
    use super::*;

    #[test]
    fn an_attempt_says_whether_it_had_a_machine_how_it_ended_and_when() {
        let script = ScriptedGh::new(&[Answer::ok(
            r#"{"jobs": [
                {"id": 11, "name": "Tests on macOS", "status": "completed", "conclusion": "failure", "run_attempt": 1, "runner_id": 1000006300, "started_at": "2026-12-20T09:51:00Z", "completed_at": "2026-12-20T09:58:00Z"},
                {"id": 12, "name": "Tests on macOS", "status": "completed", "conclusion": "cancelled", "run_attempt": 2, "runner_id": 0},
                {"id": 13, "name": "Tests on macOS", "status": "queued", "conclusion": null, "run_attempt": 3, "runner_id": null}
            ]}"#,
        )]);
        let attempts = script
            .gh()
            .job_attempts(&repo("o/r"), 5)
            .expect("the attempts");
        let attempt = |attempt, machine, conclusion| JobAttempt {
            id: 10 + attempt,
            name: "Tests on macOS".into(),
            attempt,
            machine,
            status: match attempt {
                3 => RunStatus::Other("queued".into()),
                _ => RunStatus::Completed,
            },
            conclusion,
            started: (attempt == 1)
                .then(|| "2026-12-20T09:51:00+00:00".parse().expect("a time")),
            ended: (attempt == 1)
                .then(|| "2026-12-20T09:58:00+00:00".parse().expect("a time")),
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
        assert!(argv.contains(
            &"repos/o/r/actions/runs/5/jobs?filter=all&per_page=100".to_owned()
        ));
        assert!(argv.contains(&"--paginate".to_owned()));
    }

    /// What GitHub notes on a job of a run that a person stopped.
    const STOPPED: &str = r#"[
        {"annotation_level": "failure", "message": "The run was canceled by @octocat."},
        {"annotation_level": "failure", "message": "The operation was canceled."}
    ]"#;

    /// GitHub's answers for five runs of this repository's workflows, cut to a job's name, times and end.
    /// Breaks: read no note of a job cut off on its machine, and a time limit's reads as a person's stop; or count that
    /// stop as red, a job cancelled on its machine as given up, or a run without jobs as one without a machine.
    #[test]
    fn a_runs_jobs_say_what_became_of_its_tests() {
        let cases = [
            (
                "two tries were given up and the third passed",
                "macos",
                &[include_str!("fixtures/run-jobs/51263689290.json")][..],
                Tested::Passed,
            ),
            (
                "three tries were given up",
                "macos",
                &[include_str!("fixtures/run-jobs/51236801451.json")],
                Tested::NoMachine,
            ),
            (
                "the time limit cut the tests off",
                "macos",
                &[
                    include_str!("fixtures/run-jobs/51264710235.json"),
                    r#"[
                        {"annotation_level": "failure", "message": "The job has exceeded the maximum execution time of 2m0s"},
                        {"annotation_level": "failure", "message": "The operation was canceled."}
                    ]"#,
                ],
                Tested::Red("Lints and tests on macOS".to_owned()),
            ),
            (
                "a newer push came before it started",
                "macos",
                &[include_str!("fixtures/run-jobs/51240823502.json")],
                Tested::Open,
            ),
            (
                "a person stopped it",
                "ci",
                &[
                    include_str!("fixtures/run-jobs/51875964431.json"),
                    STOPPED,
                    STOPPED,
                ],
                Tested::Open,
            ),
        ];
        for (case, gate, answers, tested) in cases {
            let answers: Vec<Answer> =
                answers.iter().map(|answer| Answer::ok(*answer)).collect();
            let script = ScriptedGh::new(&answers);
            let jobs = script
                .gh()
                .job_attempts(&repo("o/r"), 5)
                .expect("the attempts");
            assert_eq!(Gate(gate).tested(1, &jobs), tested, "{case}");
            let failed = Gate(gate).failed(1, &jobs);
            let red = failed.first().map(|job| Tested::Red(job.name.clone()));
            assert_eq!(
                red,
                Some(tested).filter(|tested| matches!(tested, Tested::Red(_))),
                "{case}"
            );
        }
    }

    /// Breaks: take a job that ended neutral for a failed one; or one whose end nobody knows for passed.
    #[test]
    fn a_job_that_fails_nothing_leaves_its_gate_as_it_is() {
        let job = |id, name: &str, conclusion| JobAttempt {
            id,
            name: name.to_owned(),
            attempt: 1,
            machine: true,
            status: RunStatus::Completed,
            conclusion: Some(conclusion),
            started: None,
            ended: None,
        };
        let tested = |how| {
            let jobs = [job(1, "Notes", how), job(2, "ci", Conclusion::Success)];
            Gate("ci").tested(1, &jobs)
        };
        let red = || Tested::Red("Notes".to_owned());
        assert_eq!(tested(Conclusion::Failure), red());
        assert_eq!(tested(Conclusion::Stale), red());
        assert_eq!(tested(Conclusion::Other("new".to_owned())), red());
        assert_eq!(tested(Conclusion::Neutral), Tested::Passed);

        let script = ScriptedGh::new(&[Answer::ok(run("5", "1"))]);
        let link = "https://github.com/o/r/actions/runs/5";
        let link = link.parse().expect("a run");
        let read = script.gh().workflow_run(&link, "ci.yml").expect("the run");
        let run = WorkflowRun {
            conclusion: Some(Conclusion::Failure),
            ..read
        };
        let red = job(1, "Build", Conclusion::Failure);
        let jobs = vec![red.clone(), job(2, "Notes", Conclusion::Neutral)];
        let Ok(ended) = Gate("ci").ended(&run, || Ok::<_, Infallible>(jobs));
        let failed = vec![red];
        let unsaid = Vec::new();
        assert_eq!(ended, Ended::Red { failed, unsaid });
    }

    /// Break: keep the commit of the last pass, and what passed is named among what may have broken the branch.
    #[test]
    fn the_commits_merged_since_one_name_their_pull_requests() {
        let answer = include_str!("fixtures/merged.json");
        let merged = |after: Option<&str>| {
            let script = ScriptedGh::new(&[Answer::ok(answer)]);
            let head = "d".repeat(40);
            let after = after.map(|after| after.repeat(40).parse().expect("a sha"));
            let landed = script
                .gh()
                .merged(&repo("o/r"), &head, after.as_ref())
                .expect("the commits");
            landed.iter().map(Landed::to_string).collect::<Vec<_>>()
        };
        let (newest, own) = ("https://github.com/o/r/pull/12", "c".repeat(40));
        assert_eq!(merged(Some("b")), [newest, &own]);
        assert_eq!(
            merged(None),
            [newest, &own, "https://github.com/o/r/pull/10"]
        );
    }

    /// The newest commit has no check yet, and those of the one before run, were cancelled or skipped. Breaks: take one of
    /// these for a result; take an older result over a newer one; let one check that passed hide another of its name that
    /// failed; count the commits of the request that the newest one merged; or go on at or behind a commit whose checks were
    /// not all read.
    #[test]
    fn a_check_of_a_branch_is_told_by_the_newest_commit_with_a_result() {
        let answer = include_str!("fixtures/branch-checks.json");
        let script = ScriptedGh::new(&[Answer::ok(answer)]);
        let checks = script.gh().branch_checks(&repo("o/r"), "trunk");
        let BranchChecks { last, cut } = checks.expect("the checks");
        let told = |check: &LastCheck| {
            format!(
                "{} {:?} {}",
                check.name,
                check.outcome,
                &check.commit.as_str()[..1]
            )
        };
        assert_eq!(
            last.iter().map(told).collect::<Vec<_>>(),
            ["lints Passed c", "tests Failed c", "sign-off Passed b"]
        );
        let commit = "a".repeat(40).parse().expect("a commit");
        assert_eq!(cut, Some(Cut::Checks(commit)));
        assert!(script.query(0).contains("history(first: 50)"));

        let gone = r#"{"data": {"repository": {"ref": null}}}"#;
        let script = ScriptedGh::new(&[Answer::ok(gone)]);
        let refused = script.gh().branch_checks(&repo("o/r"), "trunk");
        assert!(
            matches!(&refused, Err(GitHubError::NoRef { refs, .. }) if refs == "trunk"),
            "{refused:?}"
        );
    }

    /// The newest commit merged a request whose commits took the places of the branch's own. Breaks: take what was read for
    /// all of the branch; or take a branch without merges, of which as many were read as were asked for, for one that was cut.
    #[test]
    fn a_branch_hidden_behind_a_merged_request_is_cut() {
        let commit = |own: &str, parent: &str| {
            let (own, parent) = (own.repeat(40), parent.repeat(40));
            format!(
                r#"{{"oid": "{own}", "parents": {{"nodes": [{{"oid": "{parent}"}}]}}, "statusCheckRollup": null}}"#
            )
        };
        let cut = |commits: &[String]| {
            let nodes = commits.join(", ");
            let answer = format!(
                r#"{{"data": {{"repository": {{"ref": {{"target": {{"history": {{"nodes": [{nodes}]}}}}}}}}}}}}"#
            );
            let script = ScriptedGh::new(&[Answer::ok(&answer)]);
            let checks = script.gh().branch_checks(&repo("o/r"), "trunk");
            checks.expect("the checks").cut
        };
        let (tip, merge) = (commit("d", "c"), commit("c", "b"));
        let last = "c".repeat(40).parse().expect("a commit");
        assert_eq!(cut(&[tip.clone(), merge.clone()]), None);
        assert_eq!(
            cut(&[tip, merge, commit("1", "2")]),
            Some(Cut::Commits(last))
        );
    }

    /// Break: date a merged one by its opening, or take a contributor for one of the repository's people.
    #[test]
    fn the_newest_pull_requests_say_their_state_and_who_opened_them() {
        let script = ScriptedGh::new(&[Answer::ok(include_str!("fixtures/newest.json"))]);
        let newest = script.gh().newest(&repo("o/r")).expect("the headlines");
        let told = |one: &Headline| {
            let inside = one.opened_inside();
            format!(
                "{} {} {} {} {inside}",
                one.pr, one.title, one.state, one.since
            )
        };
        assert_eq!(
            newest.iter().map(told).collect::<Vec<_>>(),
            [
                "https://github.com/o/r/pull/12 Pay twice at most open 2026-12-20T10:00:00+00:00 true",
                "https://github.com/o/r/pull/11 Name the fee merged 2026-12-19T10:00:00+00:00 false",
                "https://github.com/o/r/pull/10 Old account merged 2026-12-02T10:00:00+00:00 false",
            ]
        );
    }

    /// Break: take an account that GitHub does not know for one without a repository.
    #[test]
    fn an_account_lists_its_repositories_and_one_that_is_not_there_none() {
        let answer = r#"{"data":{"repositoryOwner":{"repositories":{"nodes":[{"nameWithOwner":"Acme/Site"},{"nameWithOwner":"acme/garden"}]}}}}"#;
        let gone = r#"{"data":{"repositoryOwner":null}}"#;
        let script = ScriptedGh::new(&[Answer::ok(answer), Answer::ok(gone)]);
        let repos = script.gh().repositories("acme").expect("the repositories");
        assert_eq!(repos, [repo("acme/site"), repo("acme/garden")]);
        let refused = script.gh().repositories("nobody").expect_err("no account");
        assert!(
            refused.to_string().contains("the repositories of nobody"),
            "{refused}"
        );
    }

    /// The answer has the shape of one that GitHub gave, with other names. Break: take a fork's for the repository's own, a
    /// draft for a ready one, the added lines for all, or a colleague's for ours.
    #[test]
    fn the_open_pull_requests_say_what_they_change_and_whose_they_are() {
        let script = ScriptedGh::new(&[Answer::ok(include_str!("fixtures/open.json"))]);
        let open = script.gh().open_pulls(&repo("o/r")).expect("the open ones");
        let told = |one: &OpenPull| {
            let OpenPull {
                pr,
                draft,
                opened,
                branch,
                base,
                fork,
                ours,
                lines,
                files,
                commits,
                ..
            } = one;
            let commits = commits.len();
            format!(
                "{pr} {opened} {branch} to {base}, draft {draft}, fork {fork}, ours {ours}, {lines} lines, {files:?}, {commits}"
            )
        };
        assert_eq!(
            open.iter().map(told).collect::<Vec<_>>(),
            [
                r#"https://github.com/o/r/pull/14 2026-12-27T20:17:36+00:00 noon to main, draft false, fork false, ours true, 34 lines, ["changes/noon.md", "src/oven.rs"], 2"#,
                "https://github.com/o/r/pull/12 2026-12-26T21:14:39+00:00 bread to noon, draft true, fork true, ours false, 8 lines, [], 1",
            ]
        );
    }

    #[test]
    fn a_job_of_another_shape_fails() {
        let script = ScriptedGh::new(&[Answer::ok(
            r#"{"jobs": [{"id": 5, "status": "completed"}]}"#,
        )]);
        let jobs = script.gh().run_jobs(&repo("o/r"), 5);
        assert!(matches!(jobs, Err(GitHubError::Shape { .. })), "{jobs:?}");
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

/// GitHub's ci.yml runs with status=in_progress and per_page=1, keeping only the fields read by Gh.
#[test]
fn a_live_run_has_no_conclusion() {
    let script = ScriptedGh::new(&[Answer::ok(include_str!("in_progress.json"))]);
    let runs = script
        .gh()
        .runs(&repo("xgreenx/co"), "ci.yml", "pull_request", None)
        .expect("the workflow runs");
    let [run] = runs.as_slice() else {
        panic!("expected the one recorded run");
    };
    assert_eq!(run.id, 52_397_343_991);
    assert_eq!(run.conclusion, None);
}
