//! `prs.read`: which PRs GitHub is asked about, in how many reads and when, and what is answered when it does not.

use co_core::daemon::Serves as _;
use co_core::{At, Clock, PrSettled, PrState, PullRequestRef};
use co_fixtures::github::{Batch, FakeGitHub, ci_at};
use co_fixtures::tasks::{AT, REPO, TaskFolder, URL, session};
use co_github::{Ci, RollupState, Settlement};
use co_messages::members::KeptStaff;
use co_messages::messages::mailroom::{History, Mailroom};
use co_messages::messages::room::{Part, Room};
use co_watch::event::GitHubEvent;
use co_watch::hook::Kind;
use co_watch::prs::{Ask, Checks, Document, Hears as _, PERIOD, Prs, Standing, VERSION};
use jiff::Timestamp;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;

/// An open PR beside [`URL`], and a merged and a closed one no task records.
const OPEN: &str = "https://github.com/acme-labs/engine/pull/33";
const MERGED: &str = "https://github.com/ada/company/pull/4";
const CLOSED: &str = "https://github.com/ada/company/pull/53";
/// The head of [`URL`], and of every other PR.
const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER: &str = "89abcdef0123456789abcdef0123456789abcdef";

/// A clock the test moves, started at [`AT`].
struct Hands(Mutex<Timestamp>);

impl Hands {
    fn pass(&self, time: Duration) {
        let mut now = self.0.lock().expect("an unpoisoned clock");
        *now += time;
    }
}

impl Clock for Hands {
    fn now(&self) -> Timestamp {
        *self.0.lock().expect("an unpoisoned clock")
    }
}

/// The route over a task whose developer linked [`URL`], with the GitHub it reads and its clock.
struct Board {
    folder: TaskFolder,
    task: String,
    github: Arc<FakeGitHub>,
    clock: Arc<Hands>,
    prs: Prs<FakeGitHub>,
    room: Arc<Room>,
    /// Where the room's messages lie.
    _messages: TempDir,
}

impl Board {
    fn open() -> Board {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let mut github = FakeGitHub::default();
        for (url, state, head) in [
            (URL, PrState::Open, HEAD),
            (OPEN, PrState::Open, OTHER),
            (MERGED, PrState::Merged, OTHER),
            (CLOSED, PrState::Closed, OTHER),
        ] {
            let settlement = Settlement {
                state,
                at: None,
                by: String::new(),
                branch: "t010-board-prs".into(),
                fork: false,
                head: head.into(),
                commit: None,
            };
            github.settled.insert(url.to_owned(), settlement);
        }
        let red = Ci {
            failing: vec!["Tests".into()],
            ..checks(HEAD, Some(RollupState::Failure))
        };
        github.ci = [
            (URL.to_owned(), red),
            (OPEN.to_owned(), checks(OTHER, Some(RollupState::Pending))),
        ]
        .into();
        let github = Arc::new(github);
        let clock = Arc::new(Hands(Mutex::new(AT.parse().expect("a moment"))));
        let staff = Arc::new(KeptStaff::of(Arc::clone(folder.shared())));
        let messages = tempfile::tempdir().expect("a folder");
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let at = AT.parse().expect("a moment");
        let mailroom = Mailroom::start(messages.path(), &history, at).expect("a start");
        let room = Arc::new(Room::of(mailroom));
        Board {
            prs: Prs::of(staff, Arc::clone(&github), clock.clone(), Arc::clone(&room)),
            room,
            _messages: messages,
            folder,
            task,
            github,
            clock,
        }
    }

    /// The answer to a board that draws `urls`.
    fn draw(&self, urls: &[&str]) -> Document {
        let prs = urls.iter().map(|url| pr(url)).collect();
        self.prs.serve(Ask { prs }).expect("the store reads")
    }

    /// The PRs GitHub's `batch` read last asked about since the last look; none when it was not read.
    fn asked(&self, batch: Batch) -> Option<BTreeSet<String>> {
        let mut batched = self.github.batched.lock().expect("an unpoisoned read");
        batched.remove(&batch).map(BTreeSet::from_iter)
    }

    /// GitHub announces `kind` on the task's repo, naming a PR by `number` or by `head`.
    fn hears(&self, kind: Kind, number: Option<u64>, head: Option<&str>) {
        self.prs.hear(&GitHubEvent {
            delivery: Some("72d3162e-cc78-11e3-81ab-4c9367dc0958".parse().expect("a delivery id")),
            kind,
            repo: REPO.parse().expect("a repo"),
            number,
            head: head.map(|head| head.parse().expect("a sha")),
            outside: None,
            going: false,
        });
    }

    /// The next `batch` read fails.
    fn fails(&self, batch: Batch) {
        self.github
            .failing_once
            .lock()
            .expect("an unpoisoned list")
            .insert(batch);
    }
}

fn pr(url: &str) -> PullRequestRef {
    url.parse().expect("a PR link")
}

/// CI on `head` in `state`, no check named.
fn checks(head: &str, state: Option<RollupState>) -> Ci {
    ci_at(head, state, "t010-board-prs", "main")
}

fn standing(state: PrState, ci: Checks, failing: &[&str]) -> Standing {
    Standing {
        state,
        ci,
        failing: failing.iter().map(|&name| name.to_owned()).collect(),
        since: None,
    }
}

fn set(urls: &[&str]) -> Option<BTreeSet<String>> {
    Some(urls.iter().map(|&url| url.to_owned()).collect())
}

/// Every PR of a board is in one read of GitHub, the checks in a second for the open ones alone. Break: read each PR
/// by itself, or read a merged PR's checks.
#[test]
fn a_board_s_prs_are_read_together() {
    let board = Board::open();
    let document = board.draw(&[URL, OPEN, MERGED, CLOSED]);
    assert_eq!(board.asked(Batch::Settlements), set(&[URL, OPEN, MERGED, CLOSED]));
    assert_eq!(board.asked(Batch::Checks), set(&[URL, OPEN]));
    let prs = [
        (pr(URL), standing(PrState::Open, Checks::Failing, &["Tests"])),
        (pr(OPEN), standing(PrState::Open, Checks::Pending, &[])),
        (pr(MERGED), standing(PrState::Merged, Checks::None, &[])),
        (pr(CLOSED), standing(PrState::Closed, Checks::None, &[])),
    ];
    let expected = Document {
        v: VERSION,
        prs: prs.into(),
        failed: None,
    };
    assert_eq!(document, expected);
}

/// Break: print the state in lowercase, as a task's log has it, and the board takes no PR for an open one.
#[test]
fn the_document_prints_a_state_in_capitals() {
    for (state, word) in [
        (PrState::Open, "OPEN"),
        (PrState::Merged, "MERGED"),
        (PrState::Closed, "CLOSED"),
    ] {
        let stands = standing(state, Checks::None, &[]);
        let printed = serde_json::to_string(&stands).expect("a standing prints");
        assert_eq!(
            printed,
            format!(r#"{{"state":"{word}","ci":"none","failing":[],"since":null}}"#)
        );
        assert_eq!(
            serde_json::from_str::<Standing>(&printed).expect("a standing reads"),
            stands
        );
    }
}

/// A PR its task records as merged is answered from the store. Break: ask GitHub for every PR.
#[test]
fn a_pr_its_task_records_as_merged_is_not_read() {
    let board = Board::open();
    let merged = PrSettled {
        url: URL.to_owned(),
        state: PrState::Merged,
    };
    let settled = board
        .folder
        .append(&board.task, &session("co-watch"), merged.into(), None);
    settled.expect("a settle");
    let document = board.draw(&[URL]);
    assert_eq!(document.prs[&pr(URL)], standing(PrState::Merged, Checks::None, &[]));
    assert_eq!(board.asked(Batch::Settlements), None);
}

/// An open PR is read again [`PERIOD`] after its last read, a merged one never. Break: read at every ask, or read a
/// merged PR again.
#[test]
fn an_open_pr_is_read_again_after_the_period() {
    let board = Board::open();
    board.draw(&[URL, MERGED]);
    board.asked(Batch::Settlements);
    board.clock.pass(PERIOD - Duration::from_secs(1));
    board.draw(&[URL, MERGED]);
    assert_eq!(board.asked(Batch::Settlements), None);
    board.clock.pass(Duration::from_secs(1));
    board.draw(&[URL, MERGED]);
    assert_eq!(board.asked(Batch::Settlements), set(&[URL]));
}

/// An event on a PR has the next ask read that PR alone, by its number or, for a run no PR is named of, by its head.
/// Each such event moves the room's mark of the PRs once. Break: drop either from `Prs::hear`.
#[test]
fn an_event_has_the_next_ask_read_the_pr_it_names() {
    let board = Board::open();
    board.draw(&[URL, OPEN, MERGED]);
    let number = Some(pr(URL).number);
    for (kind, number, head) in [
        (Kind::PullRequest, number, None),
        (Kind::CheckSuite, number, None),
        (Kind::WorkflowRun, None, Some(HEAD)),
        (Kind::CheckRun, None, Some(HEAD)),
    ] {
        board.asked(Batch::Settlements);
        let moves = board.room.moves(Part::Prs);
        board.hears(kind, number, head);
        assert_eq!(board.room.moves(Part::Prs), moves + 1, "{kind}");
        board.draw(&[URL, OPEN, MERGED]);
        assert_eq!(board.asked(Batch::Settlements), set(&[URL]), "{kind}");
        board.draw(&[URL, OPEN, MERGED]);
        assert_eq!(board.asked(Batch::Settlements), None, "{kind}, heard once");
    }
}

/// An event that moves neither a PR's state nor its checks, or names another PR, a head of another repository or
/// nothing, reads nothing. Break: mark every PR on any event.
#[test]
fn an_event_that_moves_no_pr_of_the_board_reads_nothing() {
    let board = Board::open();
    board.draw(&[URL, OPEN]);
    board.asked(Batch::Settlements);
    board.hears(Kind::IssueComment, Some(pr(URL).number), None);
    board.hears(Kind::PullRequestReview, Some(pr(URL).number), Some(HEAD));
    board.hears(Kind::PullRequest, Some(pr(OPEN).number), None);
    board.hears(Kind::WorkflowRun, None, Some(OTHER));
    board.hears(Kind::WorkflowRun, None, None);
    assert_eq!(board.room.moves(Part::Prs), 0);
    board.draw(&[URL, OPEN]);
    assert_eq!(board.asked(Batch::Settlements), None);
}

/// A read that fails, of the states or of the checks, leaves each PR as GitHub last told it, with that time, and says
/// why once; the next read that answers takes both back. Break: drop the kept answer or its time on a failure.
#[test]
fn a_failed_read_keeps_the_last_answer_with_its_time() {
    for batch in [Batch::Settlements, Batch::Checks] {
        let board = Board::open();
        let told = board.draw(&[URL, OPEN]);
        board.clock.pass(PERIOD);
        board.fails(batch);
        let kept = board.draw(&[URL, OPEN]);
        let at: At = AT.parse().expect("co's form of a time");
        for url in [URL, OPEN] {
            let expected = Standing {
                since: Some(at),
                ..told.prs[&pr(url)].clone()
            };
            assert_eq!(kept.prs[&pr(url)], expected, "{batch:?}");
        }
        let failed = kept.failed.expect("why GitHub did not answer");
        assert!(failed.contains("HTTP 502"), "{failed}");

        board.asked(Batch::Settlements);
        assert_eq!(board.draw(&[URL, OPEN]).prs, kept.prs, "asked again only when due");
        assert_eq!(board.asked(Batch::Settlements), None);
        board.clock.pass(PERIOD);
        assert_eq!(board.draw(&[URL, OPEN]), told, "{batch:?}");
    }
}

/// A first read that fails names no PR and says why. Break: leave `failed` out for a PR never read.
#[test]
fn a_first_read_that_fails_answers_why() {
    let board = Board::open();
    board.fails(Batch::Settlements);
    let document = board.draw(&[URL]);
    assert_eq!(document.prs.len(), 0);
    assert!(document.failed.is_some());
}

/// A PR GitHub does not hold, or hides from this login, is left out with no failure.
#[test]
fn a_pr_github_does_not_hold_is_left_out() {
    let board = Board::open();
    let document = board.draw(&["https://github.com/ada/company/pull/9999"]);
    assert_eq!((document.prs.len(), document.failed), (0, None));
}

/// The rollup's state decides: a success is passing, one still running pending, and a head with no check none.
#[test]
fn a_head_s_checks_read_as_github_s_rollup() {
    for (state, expected) in [
        (Some(RollupState::Success), Checks::Passing),
        (Some(RollupState::Failure), Checks::Failing),
        (Some(RollupState::Error), Checks::Failing),
        (Some(RollupState::Pending), Checks::Pending),
        (Some(RollupState::Expected), Checks::Pending),
        (None, Checks::None),
    ] {
        assert_eq!(Checks::from(&checks(HEAD, state)), expected, "{state:?}");
    }
}
