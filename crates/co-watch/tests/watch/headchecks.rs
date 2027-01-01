//! How often GitHub is read for the checks at a PR's head, over the events of its CI.

use co_core::{
    Clock as _,
    PullRequestRef,
    SystemClock,
    daemon::Serves as _,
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
    Base,
    Carry,
    Ci,
    Gh,
    GitHub as _,
    Hooks,
    KeptCarry,
    Known,
    Size,
};
use co_messages::messages::room::{
    Part,
    Room,
};
use co_watch::{
    event::{
        GitHubEvent,
        PrChange,
    },
    headchecks::{
        HeadChecks,
        LiveChecks,
    },
    hook::{
        Kind,
        Misses,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use std::{
    slice,
    sync::{
        Arc,
        mpsc,
    },
};
use tempfile::TempDir;

const PR: &str = "https://github.com/acme-labs/engine/pull/41";
const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
/// GitHub's answers: two checks run; one failed beside one that runs; all ended.
const RUNNING: &str = include_str!("headchecks/running.json");
const RED: &str = include_str!("headchecks/red.json");
const ENDED: &str = include_str!("headchecks/ended.json");

/// The checks of [`PR`], and the `gh` that answers for GitHub.
struct Asked {
    script: ScriptedGh,
    checks: Arc<HeadChecks<Gh>>,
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
            checks: Arc::new(checks),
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
            draft: None,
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

    /// How many calls reached GitHub once the checks were asked for `minutes` after the start.
    fn reads_at(&self, minutes: i64) -> usize {
        let pr = PR.parse().expect("a PR link");
        let at = Timestamp::UNIX_EPOCH + SignedDuration::from_mins(minutes);
        let read = self.checks.read(slice::from_ref(&pr), at);
        read.and_then(Answers::whole).expect("the checks");
        self.reads()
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

/// [`ENDED`] with a check run in place of its commit status.
fn runs_that_ended() -> String {
    let run = r#""id": "preview-1", "name": "preview", "conclusion": "SUCCESS", "completedAt": "2026-12-02T07:32:00Z""#;
    ENDED
        .replace("StatusContext", "CheckRun")
        .replace(r#""context": "preview""#, run)
        .replace("createdAt", "startedAt")
}

/// Checks that ended stand for an hour where the events of the repository's checks come, commit statuses too.
/// Breaks: read them every five minutes there too; or let them stand so long where no event came or none of a check, while
/// one runs, or while a workflow has yet to list its own.
#[test]
fn checks_that_ended_are_read_again_after_an_hour_where_events_come() {
    let runs = runs_that_ended();
    let suite = r#"{"id": "suite-2", "status": "QUEUED", "createdAt": "2026-12-02T07:33:00Z",
        "workflowRun": {"event": "push", "workflow": {"id": "workflow-2", "name": "nightly"}}}"#;
    let rollup = r#""statusCheckRollup": {"#;
    let waits = runs.replace(
        rollup,
        &format!(r#""checkSuites": {{"nodes": [{suite}]}}, {rollup}"#),
    );
    let (long, short) = ([1, 1, 2], [1, 2, 3]);
    for (what, told, heard, reads) in [
        ("a suite", runs.as_str(), Some(Kind::CheckSuite), long),
        ("a check", &runs, Some(Kind::CheckRun), long),
        ("a request alone", &runs, Some(Kind::PullRequest), short),
        ("a comment alone", &runs, Some(Kind::IssueComment), short),
        ("no event", &runs, None, short),
        ("one runs", RUNNING, Some(Kind::CheckSuite), short),
        ("one waits", &waits, Some(Kind::CheckSuite), short),
        ("a status", ENDED, Some(Kind::CheckSuite), long),
    ] {
        let asked = Asked::of(&[told; 3].map(Answer::ok));
        if let Some(kind) = heard {
            asked.hears(kind, false);
        }
        assert_eq!([0, 6, 61].map(|at| asked.reads_at(at)), reads, "{what}");
    }
}

/// Break: wait for an event of each repository though the App tells of its account.
#[test]
fn an_event_of_the_app_has_the_checks_of_its_accounts_stand_for_an_hour() {
    let runs = runs_that_ended();
    let pr: PullRequestRef = PR.parse().expect("a PR link");
    let elsewhere = "elsewhere".to_owned();
    for (accounts, reads) in [
        (
            vec![pr.repo.owner().to_owned(), elsewhere.clone()],
            [1, 1, 2],
        ),
        (vec![elsewhere], [1, 2, 3]),
    ] {
        let script = ScriptedGh::new(&[runs.as_str(); 3].map(Answer::ok));
        let room = Arc::new(Room::opening());
        let checks = HeadChecks::of(Arc::new(script.gh()), Arc::clone(&room));
        let asked = Asked {
            script,
            checks: Arc::new(checks.told_by(Hooks::of(&accounts))),
            room,
        };
        asked.checks.hear(&GitHubEvent {
            kind: Kind::CheckSuite,
            ..GitHubEvent::merged(
                &"https://github.com/elsewhere/shop/pull/3"
                    .parse()
                    .expect("a PR link"),
                &HEAD.parse().expect("a sha"),
            )
        });
        assert_eq!(
            [0, 6, 61].map(|at| asked.reads_at(at)),
            reads,
            "{accounts:?}"
        );
    }
}

/// Once deliveries were missed, checks that ended are read every five minutes, until an event of a check comes again.
/// Breaks: have the route of missed deliveries tell the checks nothing; let the answers kept before it stand on; or take
/// the events that came before it for word that they still come.
#[test]
fn checks_are_read_every_five_minutes_once_an_event_was_missed() {
    let runs = runs_that_ended();
    let asked = Asked::of(&[runs.as_str(); 4].map(Answer::ok));
    let known = TempDir::new().expect("a folder");
    let carry = KeptCarry::new(
        Arc::new(FakeGitHub::default()),
        Known::new(known.path()),
        Carry::monotonic(),
    );
    let (missing, missed) = mpsc::sync_channel(1);
    let (arrived, heard) = mpsc::sync_channel(1);
    let route = Misses {
        missing,
        arrived,
        carry: Arc::new(carry),
        checks: Arc::clone(&asked.checks),
    };
    asked.hears(Kind::CheckSuite, false);
    assert_eq!([0, 6].map(|at| asked.reads_at(at)), [1, 1]);
    route.serve(()).expect("it is told");
    assert_eq!(
        [missed, heard].map(|told| told.try_iter().count()),
        [1, 1],
        "a missed delivery reached the listener"
    );
    assert_eq!([7, 13].map(|at| asked.reads_at(at)), [2, 3]);
    asked.hears(Kind::CheckSuite, false);
    assert_eq!([14, 20].map(|at| asked.reads_at(at)), [4, 4]);
}

/// A request that ends, or is a draft no more, at the head that is kept has nothing read again, and is known as no draft. Its
/// push, another title or base, a label, and an end at another head have it read.
/// Breaks: read it again at its end or its ready mark; believe one whose head changed while it was closed; keep a request
/// as a draft that is none; or let an edit or a label pass.
#[test]
fn a_request_that_ends_or_is_ready_has_no_checks_read_again() {
    let runs = runs_that_ended().replace(r#""isDraft": false"#, r#""isDraft": true"#);
    let pr: PullRequestRef = PR.parse().expect("a PR link");
    let other = "f".repeat(40);
    for (change, head, reads, draft) in [
        (PrChange::Ready, HEAD, 1, false),
        (PrChange::State, HEAD, 1, true),
        (PrChange::Aside, HEAD, 2, true),
        (PrChange::Edited, HEAD, 2, true),
        (PrChange::Pushed, HEAD, 2, true),
        (PrChange::State, &other, 2, true),
        (PrChange::Ready, &other, 2, true),
    ] {
        let asked = Asked::of(&[runs.as_str(); 2].map(Answer::ok));
        assert_eq!(asked.reads_at(0), 1);
        asked.checks.hear(&GitHubEvent {
            change: Some(change),
            ..GitHubEvent::merged(&pr, &head.parse().expect("a sha"))
        });
        assert_eq!(asked.reads_at(1), reads, "{change:?} at {head}");
        let (_, ci, _) = &asked.checks.told(Timestamp::UNIX_EPOCH)[0];
        assert_eq!(ci.draft, draft, "{change:?} at {head}");
    }
}

/// Something done beside a request, as a label or another text, has its checks read again only where it names another head,
/// another base or the other draft state.
/// Breaks: read them at each label, or at each of a draft; or believe what was read before a push, a changed base or a return
/// to draft whose event was lost.
#[test]
fn what_is_done_beside_a_request_moves_no_check_of_its_head() {
    let pr: PullRequestRef = PR.parse().expect("a PR link");
    let other = "f".repeat(40);
    let into = |branch: &str| Base {
        branch: branch.to_owned(),
        tip: other.parse().expect("a sha"),
    };
    for (held, head, base, draft, reads) in [
        (false, HEAD, "main", false, 1),
        (true, HEAD, "main", true, 1),
        (false, &other, "main", false, 2),
        (false, HEAD, "next", false, 2),
        (false, HEAD, "main", true, 2),
        (true, HEAD, "main", false, 2),
    ] {
        let runs = runs_that_ended()
            .replace(r#""isDraft": false"#, &format!(r#""isDraft": {held}"#));
        let asked = Asked::of(&[runs.as_str(); 2].map(Answer::ok));
        assert_eq!(asked.reads_at(0), 1);
        asked.checks.hear(&GitHubEvent {
            change: Some(PrChange::Aside),
            base: Some(into(base)),
            draft: Some(draft),
            ..GitHubEvent::merged(&pr, &head.parse().expect("a sha"))
        });
        assert_eq!(asked.reads_at(1), reads, "{held}: {head}, {base}, {draft}");
    }
}

/// A request whose push and ready mark brought no event is known at its new head and as no draft once any later event of
/// it comes, such as a label's.
/// Break: have an event that changes neither its head nor its draft state keep the answer from before it.
#[test]
fn a_later_event_of_a_request_mends_what_a_lost_one_left() {
    let runs = runs_that_ended();
    let pr: PullRequestRef = PR.parse().expect("a PR link");
    let other = "f".repeat(40);
    let before = runs.replace(r#""isDraft": false"#, r#""isDraft": true"#);
    let after = runs.replace(HEAD, &other);
    let asked = Asked::of(&[before, after].map(|answer| Answer::ok(&answer)));
    let stands = || {
        let (_, ci, _) = asked.checks.told(Timestamp::UNIX_EPOCH).remove(0);
        (ci.head.to_string(), ci.draft)
    };
    asked.reads_at(0);
    assert_eq!(stands(), (HEAD.to_owned(), true));

    asked.checks.hear(&GitHubEvent {
        change: Some(PrChange::Aside),
        ..GitHubEvent::merged(&pr, &other.parse().expect("a sha"))
    });
    asked.reads_at(1);
    assert_eq!(stands(), (other, false));
}

/// Every client of GitHub that a program opens has the checks of a head read once for all of them, and again once an event
/// moved them. One of a repository whose events do not come here reads it at each ask.
/// Breaks: ask GitHub in each client all the same; or let an answer stand there that no event would move.
#[test]
fn every_client_of_a_program_shares_one_read_of_a_heads_checks() {
    let runs = runs_that_ended();
    let pr: PullRequestRef = PR.parse().expect("a PR link");
    for (heard, reads) in [(true, [2, 3, 4]), (false, [2, 4, 6])] {
        let asked = Asked::of(&[runs.as_str(); 6].map(Answer::ok));
        let live = LiveChecks::default();
        let clients =
            [(); 2].map(|()| asked.script.gh().checked_by(Arc::new(live.clone())));
        let both = || {
            for client in &clients {
                let read = client.checks(slice::from_ref(&pr));
                assert!(read.and_then(Answers::whole).expect("the checks")[&pr].ended());
            }
            asked.reads()
        };
        let before = both();
        live.follow(Arc::clone(&asked.checks));
        if heard {
            asked.hears(Kind::CheckSuite, false);
        }
        let kept = both();
        if heard {
            asked.hears(Kind::CheckSuite, false);
        }
        assert_eq!([before, kept, both()], reads, "its events come: {heard}");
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
