//! The four fixed acts of a button against made-up answers of GitHub: what the owner reads, what stops an act, the call
//! each makes, and a workflow that starts on another commit.

use std::collections::BTreeMap;

use co_core::{Build, Buttons};
use co_fixtures::github::{Answer, ScriptedGh};
use co_messages::button::fixed::{Fixed, FixedError, Look};
use co_messages::button::{Act, Shown};

const HEAD: &str = "5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c";
const LATER: &str = "5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d";
const RUN: &str = "https://github.com/acme/deployment/actions/runs/7";
const PAGE: &str = "https://github.com/acme/deployment/releases/tag/v1.4.0";

/// GitHub as it answers a test's calls, in order.
struct Desk {
    gh: ScriptedGh,
    buttons: Buttons,
}

impl Desk {
    fn open(answers: &[Answer]) -> Desk {
        Desk {
            gh: ScriptedGh::new(answers),
            buttons: Build::compiled().buttons().expect("the sample reads"),
        }
    }

    fn look(&self, act: &Act) -> Look {
        let github = self.gh.gh();
        let fixed = Fixed {
            github: &github,
            buttons: &self.buttons,
        };
        fixed.look(act).expect("GitHub answers")
    }

    /// What the owner reads of `act`, which nothing stops.
    fn shown(&self, act: &Act) -> Shown {
        match self.look(act) {
            Look::Ready(shown) => *shown,
            Look::Stopped(why) => panic!("stopped: {why:?}"),
        }
    }

    fn run(&self, act: &Act) -> Result<String, FixedError> {
        let github = self.gh.gh();
        let fixed = Fixed {
            github: &github,
            buttons: &self.buttons,
        };
        fixed.run(act)
    }

    /// Each call that writes: its method, its address and its body.
    fn written(&self) -> Vec<(String, String, String)> {
        let calls = self.gh.calls().into_iter().enumerate();
        let written = calls.filter_map(|(n, call)| {
            let at = call.iter().position(|part| part == "-X")?;
            let body = self.gh.body(n + 1).expect("a write has a body");
            Some((call[at + 1].clone(), call[at + 2].clone(), body))
        });
        written.collect()
    }
}

fn commit(sha: &str) -> Answer {
    Answer::ok(format!(r#"{{"sha": "{sha}"}}"#))
}

/// The run [`RUN`] of `roll.yml` at `sha`, from `main` of `from`.
fn run_at(sha: &str, from: &str, event: &str, attempt: u32, status: &str) -> Answer {
    Answer::ok(format!(
        r#"{{"id": 7, "html_url": "{RUN}", "path": ".github/workflows/roll.yml", "head_repository": {{"full_name": "{from}"}}, "head_branch": "main", "head_sha": "{sha}", "event": "{event}", "status": "{status}", "conclusion": null, "run_attempt": {attempt}, "run_started_at": "2026-12-03T08:00:00Z"}}"#
    ))
}

fn waits_for(environment: &str, approvable: bool) -> Answer {
    Answer::ok(format!(
        r#"[{{"environment": {{"id": 31, "name": "{environment}"}}, "current_user_can_approve": {approvable}}}]"#
    ))
}

/// The draft of v1.4.0 with one file of `digest`.
fn draft(text: &str, digest: &str) -> Answer {
    Answer::ok(format!(
        r#"{{"tag_name": "v1.4.0", "name": "Spring", "body": "{text}", "draft": true, "prerelease": false, "assets": [{{"name": "site.tar.gz", "digest": {digest}}}]}}"#
    ))
}

fn start(network: &str) -> Act {
    let inputs = [("network", network), ("image", "shop")];
    let inputs = inputs.map(|(name, value)| (name.to_owned(), value.to_owned()));
    Act::StartWorkflow {
        repo: "acme/deployment".parse().expect("a repository"),
        workflow: "roll.yml".parse().expect("a workflow's file"),
        branch: "main".into(),
        head: HEAD.parse().expect("a sha"),
        inputs: inputs.into(),
    }
}

fn rerun() -> Act {
    Act::Rerun {
        run: RUN.parse().expect("a run"),
        attempt: 1,
        head: HEAD.parse().expect("a sha"),
    }
}

fn approve_run(environment: &str) -> Act {
    Act::ApproveRun {
        run: RUN.parse().expect("a run"),
        attempt: 1,
        environment: environment.into(),
        head: HEAD.parse().expect("a sha"),
    }
}

fn publish() -> Act {
    Act::PublishRelease {
        repo: "acme/deployment".parse().expect("a repository"),
        release: 9,
        tag: "v1.4.0".into(),
        head: HEAD.parse().expect("a sha"),
        prerelease: false,
        text: "Seeds by weight.".into(),
        files: BTreeMap::from([("site.tar.gz".to_owned(), "sha256:aa".to_owned())]),
    }
}

/// A known act says what it does and is pressed once; on mainnet its sentence is the second question. Break: drop the
/// sentence of an act that one press does.
#[test]
fn a_start_says_what_it_does() {
    let says = "The network named above gets the image named above.";
    let testnet = Desk::open(&[commit(HEAD)]).shown(&start("testnet"));
    assert_eq!(testnet.again, None);
    let told = testnet.facts.iter().find(|part| part.name == "What it does");
    assert_eq!(told.map(|part| part.text.as_str()), Some(says));
    let mainnet = Desk::open(&[commit(HEAD)]).shown(&start("mainnet"));
    assert_eq!(mainnet.again.as_deref(), Some(says));
}

/// Break: start it without a look at the branch.
#[test]
fn a_branch_that_moved_starts_nothing() {
    let desk = Desk::open(&[commit(LATER)]);
    let stopped = desk.run(&start("testnet")).expect_err("a stop");
    assert!(matches!(stopped, FixedError::Stopped(_)), "{stopped}");
    assert!(!stopped.open());
    assert_eq!(desk.written(), []);
}

/// Break: name the branch without `refs/heads/`, and a tag of its name starts in its place.
#[test]
fn a_workflow_starts_on_the_branch_with_its_inputs() {
    let started = Answer::ok(r#"{"workflow_run_id": 7}"#);
    let ran = run_at(HEAD, "acme/deployment", "workflow_dispatch", 1, "queued");
    let desk = Desk::open(&[commit(HEAD), started, ran]);
    assert_eq!(desk.run(&start("testnet")).expect("a run"), RUN);
    let call = (
        "POST".to_owned(),
        "repos/acme/deployment/actions/workflows/roll.yml/dispatches".to_owned(),
        r#"{"ref":"refs/heads/main","inputs":{"image":"shop","network":"testnet"}}"#.to_owned(),
    );
    assert_eq!(desk.written(), [call]);
}

/// Break: leave out the read of the run that started.
#[test]
fn a_run_on_another_commit_is_cancelled() {
    let answers = |cancel| {
        let ran = run_at(LATER, "acme/deployment", "workflow_dispatch", 1, "queued");
        [commit(HEAD), Answer::ok(r#"{"workflow_run_id": 7}"#), ran, cancel]
    };
    let desk = Desk::open(&answers(Answer::ok("{}")));
    let error = desk.run(&start("testnet")).expect_err("another commit");
    assert!(matches!(error, FixedError::OtherCommit { .. }), "{error}");
    let cancelled = &desk.written()[1];
    assert_eq!(cancelled.1, "repos/acme/deployment/actions/runs/7/cancel");
    let desk = Desk::open(&answers(Answer::failed("gh: Conflict (HTTP 409)")));
    let error = desk.run(&start("testnet")).expect_err("it goes on");
    assert!(matches!(error, FixedError::NotCancelled { .. }), "{error}");
}

/// An act GitHub refused was not done; one it didn't answer may have been. Break: call each failure a refusal.
#[test]
fn an_act_without_an_answer_stays_open() {
    for (answer, open) in [
        (Answer::failed("gh: Forbidden (HTTP 403)"), false),
        (Answer::failed("error connecting to api.github.com"), true),
        (Answer::ok(""), true),
    ] {
        let desk = Desk::open(&[commit(HEAD), answer]);
        let error = desk.run(&start("testnet")).expect_err("no run");
        assert_eq!(error.open(), open, "{error}");
    }
}

/// Break: compare the commit alone, and a second press runs a third attempt.
#[test]
fn a_run_is_run_again_from_the_attempt_that_was_read() {
    let ended = |attempt| run_at(HEAD, "acme/deployment", "push", attempt, "completed");
    let desk = Desk::open(&[ended(1), Answer::ok("{}")]);
    assert_eq!(desk.run(&rerun()).expect("another attempt"), RUN);
    assert_eq!(desk.written()[0].1, "repos/acme/deployment/actions/runs/7/rerun");
    let desk = Desk::open(&[ended(2)]);
    assert!(matches!(desk.look(&rerun()), Look::Stopped(why) if why.len() == 1));
    let goes_on = run_at(HEAD, "acme/deployment", "push", 1, "in_progress");
    assert!(matches!(Desk::open(&[goes_on]).look(&rerun()), Look::Stopped(why) if why.len() == 1));
}

/// Break: take any environment the run waits for.
#[test]
fn a_run_is_let_into_the_environment_that_was_read() {
    let waiting = || run_at(HEAD, "acme/deployment", "workflow_dispatch", 1, "waiting");
    let desk = Desk::open(&[
        waiting(),
        waits_for("testnet", true),
        waits_for("testnet", true),
        Answer::ok("[]"),
    ]);
    assert_eq!(desk.run(&approve_run("testnet")).expect("it goes on"), RUN);
    let call = (
        "POST".to_owned(),
        "repos/acme/deployment/actions/runs/7/pending_deployments".to_owned(),
        r#"{"environment_ids":[31],"state":"approved","comment":""}"#.to_owned(),
    );
    assert_eq!(desk.written(), [call]);
    for waits in [waits_for("mainnet", true), waits_for("testnet", false)] {
        let desk = Desk::open(&[waiting(), waits]);
        assert!(matches!(desk.look(&approve_run("testnet")), Look::Stopped(why) if why.len() == 1));
    }
}

/// A fork's branch has the name of ours, and its workflow says what its author likes. Break: compare the branch's name
/// alone.
#[test]
fn a_run_from_a_fork_is_unknown() {
    let shown = |from| {
        let run = run_at(HEAD, from, "pull_request", 1, "waiting");
        Desk::open(&[run, waits_for("testnet", true)]).shown(&approve_run("testnet"))
    };
    assert_eq!(shown("acme/deployment").again, None);
    let fork = shown("passer-by/deployment");
    assert_eq!(fork.again.as_deref(), Some("I don't know what this does."));
    assert!(
        fork.facts
            .iter()
            .any(|part| part.text == "main of passer-by/deployment")
    );
}

/// Break: publish the draft as it stands by then, without what was read.
#[test]
fn a_release_is_published_as_it_was_read() {
    let none = || Answer::failed("gh: No commit found for SHA: tags/v1.4.0 (HTTP 422)");
    let as_read = || draft("Seeds by weight.", r#""sha256:aa""#);
    let shown = Desk::open(&[as_read(), none()]).shown(&publish());
    let again = shown.again.expect("a release is asked twice");
    assert!(
        again.starts_with("This publishes v1.4.0 of acme/deployment as the latest release"),
        "{again}"
    );
    let desk = Desk::open(&[as_read(), none(), Answer::ok(format!(r#"{{"html_url": "{PAGE}"}}"#))]);
    assert_eq!(desk.run(&publish()).expect("a release"), PAGE);
    let call = (
        "PATCH".to_owned(),
        "repos/acme/deployment/releases/9".to_owned(),
        format!(
            r#"{{"tag_name":"v1.4.0","target_commitish":"{HEAD}","prerelease":false,"body":"Seeds by weight.","draft":false,"make_latest":"true"}}"#
        ),
    );
    assert_eq!(desk.written(), [call]);
}

/// Break: leave the text, a file or the tag out of the comparison.
#[test]
fn a_draft_that_changed_is_not_published() {
    let none = || Answer::failed("gh: No commit found for SHA: tags/v1.4.0 (HTTP 422)");
    for answers in [
        [draft("Seeds by colour.", r#""sha256:aa""#), none()],
        [draft("Seeds by weight.", r#""sha256:bb""#), none()],
        [draft("Seeds by weight.", "null"), none()],
        [draft("Seeds by weight.", r#""sha256:aa""#), commit(LATER)],
    ] {
        let look = Desk::open(&answers).look(&publish());
        assert!(matches!(&look, Look::Stopped(why) if why.len() == 1), "{look:?}");
    }
}

/// Break: answer a merge as done.
#[test]
fn a_merge_is_none_of_the_four() {
    let approve = Act::Approve {
        pr: "https://github.com/acme/site/pull/12".parse().expect("a pull request"),
        head: HEAD.parse().expect("a sha"),
    };
    let desk = Desk::open(&[Answer::ok("{}")]);
    assert!(matches!(desk.run(&approve), Err(FixedError::PullRequest)));
    assert_eq!(desk.gh.calls().len(), 0);
}
