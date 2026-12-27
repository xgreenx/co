//! How often GitHub is read for the checks at a PR's head, over the events of its CI.

use co_core::{
    Clock as _,
    PullRequestRef,
    SystemClock,
};
use co_fixtures::github::{
    Answer,
    FakeGitHub,
    SIGNED_OFF,
    ScriptedGh,
    ci_at,
};
use co_github::{
    Answers,
    Ci,
    Gh,
    Size,
};
use co_messages::messages::room::{
    Part,
    Room,
};
use co_watch::{
    event::GitHubEvent,
    headchecks::HeadChecks,
    hook::Kind,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use std::{
    slice,
    sync::Arc,
};

const PR: &str = "https://github.com/acme-labs/engine/pull/41";
const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
/// GitHub's answers: two checks run; one failed beside one that runs; all ended.
const RUNNING: &str = include_str!("headchecks/running.json");
const RED: &str = include_str!("headchecks/red.json");
const ENDED: &str = include_str!("headchecks/ended.json");

/// The checks of [`PR`], and the `gh` that answers for GitHub.
struct Asked {
    script: ScriptedGh,
    checks: HeadChecks<Gh>,
    room: Arc<Room>,
}

impl Asked {
    /// GitHub gives `answers` in order.
    fn of(answers: &[Answer]) -> Asked {
        let script = ScriptedGh::new(answers);
        let room = Arc::new(Room::opening());
        let checks = HeadChecks::of(Arc::new(script.gh()), Arc::clone(&room));
        Asked {
            script,
            checks,
            room,
        }
    }

    /// GitHub announces `kind` at [`HEAD`], its CI `going` on or not.
    fn hears(&self, kind: Kind, going: bool) {
        let PullRequestRef { repo, number } = PR.parse().expect("a PR link");
        self.checks.hear(&GitHubEvent {
            delivery: None,
            kind,
            repo,
            number: Some(number),
            branch: None,
            workflow: None,
            base: None,
            head: Some(HEAD.parse().expect("a sha")),
            outside: None,
            going,
            change: None,
        });
    }

    /// The checks two readers get, one after the other, that still run; none when a read failed.
    fn running(&self) -> [Option<Vec<String>>; 2] {
        let pr = PR.parse().expect("a PR link");
        [(); 2].map(|()| {
            let read = self
                .checks
                .read(slice::from_ref(&pr), Timestamp::UNIX_EPOCH)
                .ok()?
                .whole()
                .ok()?;
            Some(read[&pr].running.clone())
        })
    }

    /// How many calls reached GitHub.
    fn reads(&self) -> usize {
        self.script.calls().len()
    }
}

/// A red run is read once as its checks start, once at the first red one and once when its suite has ended, whoever
/// asks; a rerun's start is read again. Break: have a job that starts or passes, a second red one or a workflow's run
/// move the checks, or the first red one, a suite's end or a rerun move nothing.
#[test]
fn a_run_of_ci_is_read_at_its_start_at_the_first_red_and_at_its_end() {
    let asked = Asked::of(&[RUNNING, RED, ENDED, RUNNING].map(Answer::ok));
    let both = |names: &[&str]| {
        [(); 2].map(|()| Some(names.iter().map(ToString::to_string).collect::<Vec<_>>()))
    };
    let (goes_on, ended) = (true, false);
    for (events, running, reads) in [
        (vec![], vec!["tests", "lints"], 1),
        (
            vec![
                (Kind::CheckRun, goes_on),
                (Kind::CheckSuite, goes_on),
                (Kind::WorkflowRun, ended),
            ],
            vec!["tests", "lints"],
            1,
        ),
        (vec![(Kind::CheckRun, ended)], vec!["tests"], 2),
        (
            vec![
                (Kind::CheckRun, ended),
                (Kind::CheckRun, goes_on),
                (Kind::WorkflowRun, ended),
            ],
            vec!["tests"],
            2,
        ),
        (vec![(Kind::CheckSuite, ended)], vec![], 3),
        (vec![(Kind::WorkflowRun, ended)], vec![], 3),
        (vec![(Kind::CheckRun, goes_on)], vec!["tests", "lints"], 4),
    ] {
        for &(kind, going) in &events {
            asked.hears(kind, going);
        }
        assert_eq!(asked.running(), both(&running), "after {events:?}");
        assert_eq!(asked.reads(), reads, "after {events:?}");
    }
}

/// What GitHub last told stays known with the time it was asked, also once an event moved it, and telling it asks
/// nobody; the read alone moves the runs' mark. Break: let go of an answer when an event moves its PR, and nothing is
/// told; or move no mark, or one for each who asks.
#[test]
fn the_last_answer_is_told_without_a_read() {
    let asked = Asked::of(&[Answer::ok(RUNNING)]);
    assert!(asked.checks.told(Timestamp::UNIX_EPOCH).is_empty());
    asked.running();
    asked.hears(Kind::CheckRun, false);
    let told = asked.checks.told(Timestamp::UNIX_EPOCH);
    let [(pr, ci, at)] = told.as_slice() else {
        panic!("one PR is told: {told:?}")
    };
    assert_eq!((pr.to_string().as_str(), *at), (PR, Timestamp::UNIX_EPOCH));
    assert_eq!(ci.running, ["tests", "lints"]);
    assert_eq!((asked.reads(), asked.room.moves(Part::Runs)), (1, 1));
    let later = Timestamp::UNIX_EPOCH + SignedDuration::from_secs(1);
    assert!(asked.checks.told(later).is_empty());
}

/// The size stands with the head it was told of, also once an event moved it, and the next read brings that of the new
/// one. Break: keep the first size; or tell one that GitHub did not.
#[test]
fn a_new_head_brings_its_size() {
    let pushed = RUNNING
        .replace(HEAD, "89abcdef0123456789abcdef0123456789abcdef")
        .replace("\"changedFiles\": 3", "\"changedFiles\": 5")
        .replace("\"additions\": 10", "\"additions\": 523");
    let asked = Asked::of(&[Answer::ok(RUNNING), Answer::ok(pushed)]);
    let pr = PR.parse().expect("a PR link");
    let first = Size {
        files: 3,
        added: 10,
        removed: 2,
    };
    assert_eq!(asked.checks.size(&pr), None);
    asked.running();
    assert_eq!(asked.checks.size(&pr), Some(first));
    asked.hears(Kind::PullRequest, false);
    assert_eq!(asked.checks.size(&pr), Some(first));
    asked.running();
    let second = Size {
        files: 5,
        added: 523,
        removed: 2,
    };
    assert_eq!(asked.checks.size(&pr), Some(second));
    assert_eq!(asked.reads(), 2);
}

/// A read that failed is no answer: the next who asks has GitHub read. Break: keep the PR as read.
#[test]
fn a_failed_read_is_asked_again() {
    let asked = Asked::of(&[Answer::failed("HTTP 502"), Answer::ok(ENDED)]);
    assert_eq!(asked.running(), [None, Some(Vec::new())]);
}

/// A head that waits for its first workflow is read again once that wait ends, though no event comes. Break: let the
/// answer stand for the whole period.
#[test]
fn a_head_without_a_workflow_is_read_again_once_its_wait_ends() {
    let now = SystemClock.now();
    let fresh = SIGNED_OFF.replace("2026-12-25T05:08:16Z", &now.to_string());
    let asked = Asked::of(&[Answer::ok(fresh), Answer::ok(ENDED)]);
    let pr = PR.parse().expect("a PR link");
    for (later, running, reads) in [
        (0, vec![Ci::FIRST_WORKFLOW], 1),
        (30, vec![Ci::FIRST_WORKFLOW], 1),
        (61, vec![], 2),
    ] {
        let read = asked
            .checks
            .read(slice::from_ref(&pr), now + SignedDuration::from_secs(later))
            .and_then(Answers::whole);
        assert_eq!(
            read.expect("the checks")[&pr].running,
            running,
            "after {later} s"
        );
        assert_eq!(asked.reads(), reads, "after {later} s");
    }
}

/// Break: fail the read for all, or leave the request that was not read out as one that GitHub does not show.
#[test]
fn a_paused_accounts_checks_are_named_as_unread_beside_the_others() {
    let elsewhere = "https://github.com/elsewhere/shop/pull/3";
    let mut github = FakeGitHub::default();
    for url in [PR, elsewhere] {
        github
            .ci
            .insert(url.to_owned(), ci_at(HEAD, None, "work", "main"));
    }
    github.paused.insert("elsewhere".to_owned());
    let checks = HeadChecks::of(Arc::new(github), Arc::new(Room::opening()));
    let prs =
        [PR, elsewhere].map(|url| url.parse::<PullRequestRef>().expect("a PR link"));
    let (told, unread) = checks
        .read(&prs, SystemClock.now())
        .expect("a part")
        .apart();
    assert_eq!(told.into_keys().collect::<Vec<_>>(), prs[..1]);
    assert_eq!(unread.prs().collect::<Vec<_>>(), [&prs[1]]);
}
