//! A workflow's start, another attempt, and the approval of a run that waits.

use std::collections::BTreeMap;

use co_core::company::OWNER_LOGIN;
use co_fixtures::github::{
    Answer,
    ScriptedGh,
};
use co_github::{
    Act,
    Acting,
    Before,
    RunApproval,
    Seen,
};

use super::{
    Company,
    HEAD,
    OTHER,
    before,
    commit,
    doer,
};
use crate::{
    repo,
    sha,
};

const RUN: &str = "https://github.com/acme/site/actions/runs/41";

fn start() -> Act {
    Act::StartWorkflow {
        repo: repo("acme/site"),
        workflow: "roll.yml".parse().expect("a workflow's file"),
        branch: "main".into(),
        head: sha(HEAD),
        inputs: BTreeMap::from([("network".to_owned(), "testnet".to_owned())]),
    }
}

fn rerun() -> Act {
    Act::Rerun {
        run: RUN.parse().expect("a run"),
        attempt: 1,
        head: sha(HEAD),
    }
}

fn approve_run() -> Act {
    Act::ApproveRun {
        run: RUN.parse().expect("a run"),
        attempt: 1,
        environment: "testnet".into(),
        head: sha(HEAD),
    }
}

/// A run of `roll.yml` on `main`.
#[derive(Clone, Copy)]
struct Rolled<'a> {
    id: u64,
    head: &'a str,
    attempt: u32,
    by: &'a str,
    /// What it ended as; none while it is queued.
    ended: Option<&'a str>,
}

impl<'a> Rolled<'a> {
    /// The first attempt of run 41 at [`HEAD`], started by `by`.
    fn by(by: &'a str, ended: Option<&'a str>) -> Rolled<'a> {
        Rolled {
            id: 41,
            head: HEAD,
            attempt: 1,
            by,
            ended,
        }
    }

    /// It as GitHub prints it.
    fn json(&self) -> String {
        let Rolled {
            id,
            head,
            attempt,
            by,
            ended,
        } = self;
        let (status, conclusion) = match ended {
            Some(ended) => ("completed", format!(r#""{ended}""#)),
            None => ("queued", "null".into()),
        };
        format!(
            r#"{{"id":{id},"html_url":"https://github.com/acme/site/actions/runs/{id}","path":".github/workflows/roll.yml",
            "head_repository":{{"full_name":"acme/site"}},"head_branch":"main","head_sha":"{head}",
            "event":"workflow_dispatch","status":"{status}","conclusion":{conclusion},"run_attempt":{attempt},
            "run_started_at":"2026-12-03T08:00:05Z","updated_at":"2026-12-03T08:00:05Z","display_title":"Roll testnet",
            "triggering_actor":{{"login":"{by}","type":"User"}}}}"#
        )
    }
}

/// A list of `runs`.
fn list(runs: &[String]) -> Answer {
    Answer::ok(format!(r#"{{"workflow_runs":[{}]}}"#, runs.join(",")))
}

/// The answers of a start whose run is at `head` and `ended` so.
fn starts(head: &str, ended: Option<&str>) -> Vec<Answer> {
    let run = || {
        Answer::ok(
            Rolled {
                head,
                ..Rolled::by(&OWNER_LOGIN, ended)
            }
            .json(),
        )
    };
    let given = Answer::ok(r#"{"workflow_run_id":41}"#);
    vec![list(&[]), commit(HEAD), given, run()]
}

/// The run that GitHub's answer names is the act's, and its success is the act's. Break: take the newest run of the
/// list, start a tag of the branch's name, or don't ask for the run's number.
#[test]
fn a_start_follows_the_run_github_names() {
    let script = ScriptedGh::new(&starts(HEAD, None));
    let company = Company::new(script.gh());
    let seen = company
        .doers()
        .start(&start(), &doer("owner"), &before(&OWNER_LOGIN));
    let runs = Seen::Runs {
        link: RUN.into(),
        waits: false,
    };
    assert_eq!(seen, runs);
    assert_eq!(
        script.body(3),
        r#"{"ref":"refs/heads/main","inputs":{"network":"testnet"},"return_run_details":true}"#
    );
    assert_eq!(script.writes(), 1);
    let ended =
        ScriptedGh::new(&[Answer::ok(Rolled::by(&OWNER_LOGIN, Some("success")).json())]);
    let company = Company::new(ended.gh());
    let seen = company
        .doers()
        .seen(&start(), &before(&OWNER_LOGIN), Some(RUN));
    assert!(matches!(seen, Seen::Done { .. }), "{seen:?}");
}

/// Break: leave the run on, or say "not done" while it still goes on.
#[test]
fn a_run_on_another_commit_is_cancelled() {
    for (ended, over) in [(Some("cancelled"), true), (None, false)] {
        let mut answers = starts(OTHER, None);
        answers.push(Answer::ok("{}"));
        answers.push(Answer::ok(
            Rolled {
                head: OTHER,
                ..Rolled::by(&OWNER_LOGIN, ended)
            }
            .json(),
        ));
        let script = ScriptedGh::new(&answers);
        let company = Company::new(script.gh());
        let seen = company
            .doers()
            .start(&start(), &doer("owner"), &before(&OWNER_LOGIN));
        assert_eq!(
            script.calls()[4][3],
            "repos/acme/site/actions/runs/41/cancel"
        );
        match seen {
            Seen::NotDone { why } if over => assert!(why.contains(OTHER), "{why}"),
            Seen::Unknown {
                why,
                until: Some(_),
            } if !over => assert!(why.contains(RUN), "{why}"),
            seen => panic!("{seen:?}"),
        }
    }
}

/// Break: take a run that can't be read yet for one on the right commit.
#[test]
fn a_run_github_does_not_show_yet_is_read_again() {
    let mut answers = starts(OTHER, None);
    answers.insert(3, Answer::failed("gh: Not Found (HTTP 404)"));
    answers.push(Answer::ok("{}"));
    answers.push(Answer::ok(
        Rolled {
            head: OTHER,
            ..Rolled::by(&OWNER_LOGIN, Some("cancelled"))
        }
        .json(),
    ));
    let script = ScriptedGh::new(&answers);
    let company = Company::new(script.gh());
    let seen = company
        .doers()
        .start(&start(), &doer("owner"), &before(&OWNER_LOGIN));
    assert_eq!(
        script.calls()[5][3],
        "repos/acme/site/actions/runs/41/cancel"
    );
    assert!(matches!(seen, Seen::NotDone { .. }), "{seen:?}");
}

/// Break: start whatever the branch ends at.
#[test]
fn a_branch_that_moved_starts_nothing() {
    let script = ScriptedGh::new(&[list(&[]), commit(OTHER)]);
    let company = Company::new(script.gh());
    let seen = company
        .doers()
        .start(&start(), &doer("owner"), &before(&OWNER_LOGIN));
    assert!(matches!(seen, Seen::NotDone { .. }), "{seen:?}");
    assert_eq!(script.writes(), 0);
}

/// Without GitHub's answer to the start nothing says what a run was given. Break: call one new run's success the act's,
/// give the link of one that goes on, pick one of two, or count a run that was there before.
#[test]
fn a_run_found_in_the_list_is_never_done() {
    let ended = |id| {
        Rolled {
            id,
            ..Rolled::by(&OWNER_LOGIN, Some("success"))
        }
        .json()
    };
    for (runs, again) in [
        (vec![ended(41)], false),
        (vec![Rolled::by(&OWNER_LOGIN, None).json()], true),
        (vec![ended(42), ended(41)], false),
        (vec![ended(40)], true),
    ] {
        let script = ScriptedGh::new(&[list(&runs), commit(HEAD)]);
        let company = Company::new(script.gh());
        let seen = company.doers().seen(&start(), &before(&OWNER_LOGIN), None);
        assert!(
            matches!(&seen, Seen::Unknown { until, .. } if until.is_some() == again),
            "{seen:?}"
        );
    }
}

/// Break: forget that a program started it, once its run is known.
#[test]
fn a_programs_run_is_never_done() {
    let script =
        ScriptedGh::new(&[Answer::ok(Rolled::by("ada", Some("success")).json())]);
    let company = Company::new(script.gh());
    let before = Before {
        program: true,
        ..before("ada")
    };
    let Seen::Unknown { why, until: None } =
        company.doers().seen(&start(), &before, Some(RUN))
    else {
        panic!("its inputs can't be seen")
    };
    assert!(why.contains("Roll testnet"), "{why}");
}

/// Break: take any later attempt, whoever started it.
#[test]
fn another_attempt_is_the_one_after_the_named() {
    let read = |attempt, by: &str, ended| {
        Answer::ok(
            Rolled {
                attempt,
                ..Rolled::by(by, ended)
            }
            .json(),
        )
    };
    let seen = |answer: Answer| {
        let script = ScriptedGh::new(&[answer]);
        let company = Company::new(script.gh());
        company.doers().seen(&rerun(), &before("ada"), None)
    };
    let failed = Some("failure");
    assert!(matches!(
        seen(read(1, "bea", failed)),
        Seen::Unknown { until: Some(_), .. }
    ));
    assert!(matches!(seen(read(2, "ada", None)), Seen::Runs { .. }));
    assert!(matches!(
        seen(read(2, "ada", Some("success"))),
        Seen::Done { .. }
    ));
    assert!(matches!(seen(read(2, "ada", failed)), Seen::NotDone { .. }));
    assert!(matches!(seen(read(2, "bea", None)), Seen::NotDone { .. }));
    assert!(matches!(
        seen(read(3, "ada", None)),
        Seen::Unknown { until: None, .. }
    ));
}

/// The approvals a run has, all for `testnet`: by whom, and whether each is a yes.
fn approvals(given: &[(&str, bool)]) -> Answer {
    let given = given.iter().map(|(by, yes)| {
        let state = if *yes { "approved" } else { "rejected" };
        format!(
            r#"{{"environments":[{{"name":"testnet"}}],"state":"{state}","user":{{"login":"{by}","type":"User"}}}}"#
        )
    });
    Answer::ok(format!("[{}]", given.collect::<Vec<_>>().join(",")))
}

/// Break: count an approval from before the start, somebody else's or a no, or call an answer that isn't shown yet a no.
#[test]
fn a_run_is_let_on_by_one_new_yes_of_ours() {
    let before = Before {
        approvals: vec![RunApproval {
            environment: "testnet".into(),
            by: "ada".into(),
            approved: true,
        }],
        ..before("ada")
    };
    let seen = |given: &[(&str, bool)], waits: &str| {
        let goes_on = Answer::ok(Rolled::by("ada", None).json());
        let script = ScriptedGh::new(&[approvals(given), goes_on, Answer::ok(waits)]);
        let company = Company::new(script.gh());
        company.doers().seen(&approve_run(), &before, None)
    };
    let waits =
        r#"[{"environment":{"id":31,"name":"testnet"},"current_user_can_approve":true}]"#;
    assert!(matches!(
        seen(&[("ada", true), ("ada", true)], "[]"),
        Seen::Done { .. }
    ));
    assert!(matches!(
        seen(&[("ada", true)], waits),
        Seen::Unknown { until: Some(_), .. }
    ));
    // GitHub shows the end of the wait before the answer.
    assert!(matches!(
        seen(&[("ada", true)], "[]"),
        Seen::Unknown { until: Some(_), .. }
    ));
    assert!(matches!(
        seen(&[("bea", true), ("ada", true)], "[]"),
        Seen::NotDone { .. }
    ));
    assert!(matches!(
        seen(&[("ada", false), ("ada", true)], "[]"),
        Seen::NotDone { .. }
    ));
}

/// Break: approve every environment the run waits for.
#[test]
fn an_approval_names_its_environment() {
    let waits = Answer::ok(
        r#"[{"environment":{"id":30,"name":"mainnet"},"current_user_can_approve":true},
            {"environment":{"id":31,"name":"testnet"},"current_user_can_approve":true}]"#,
    );
    let goes_on = Answer::ok(Rolled::by("ada", None).json());
    let (none, given) = (approvals(&[]), approvals(&[(&*OWNER_LOGIN, true)]));
    let script =
        ScriptedGh::new(&[none, goes_on, waits.clone(), waits, Answer::ok("[]"), given]);
    let company = Company::new(script.gh());
    let seen =
        company
            .doers()
            .start(&approve_run(), &doer("owner"), &before(&OWNER_LOGIN));
    assert!(matches!(seen, Seen::Done { .. }), "{seen:?}");
    assert_eq!(
        script.body(5),
        r#"{"environment_ids":[31],"state":"approved","comment":""}"#
    );
}
