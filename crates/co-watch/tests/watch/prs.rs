//! `prs.read`: which PRs GitHub is asked about, in how many reads and when, and what is answered when it does not.

use std::{
    collections::BTreeSet,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    PrSettled,
    PrState,
    PullRequestRef,
    daemon::Serves as _,
};
use co_fixtures::{
    clock::Hands,
    github::{
        Answer,
        Batch,
        FakeGitHub,
        ScriptedGh,
        ci_at,
    },
    tasks::{
        AT,
        REPO,
        TaskFolder,
        URL,
        commit_id,
        pull,
        session,
    },
};
use co_github::{
    Checks,
    Ci,
    RollupState,
    Settlement,
    Size,
    Title,
};
use co_messages::{
    members::KeptStaff,
    messages::room::{
        Part,
        Room,
    },
};
use co_shown::Line;
use co_watch::{
    event::GitHubEvent,
    headchecks::{
        HeadChecks,
        PERIOD,
    },
    hook::Kind,
    prs::{
        Ask,
        Document,
        Hears as _,
        Prs,
        Standing,
        TITLES,
        Titled,
        VERSION,
    },
};
use tempfile::TempDir;

use crate::{
    judge::Judge,
    moves::room,
};

/// An open PR beside [`URL`], and a merged and a closed one no task records.
const OPEN: &str = "https://github.com/acme-labs/engine/pull/33";
const MERGED: &str = "https://github.com/ada/company/pull/4";
const CLOSED: &str = "https://github.com/ada/company/pull/53";
/// The PR the sample's `page.toml` hides.
const HIDDEN: &str = "https://github.com/acme/shop/pull/70";
/// The head of [`URL`], and of every other PR.
const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER: &str = "89abcdef0123456789abcdef0123456789abcdef";

/// The failed checks of [`URL`]: one names a listed task, one holds a mark that turns text.
const RED: [&str; 3] = ["Tests", "Follow T-0008", "Lint\u{202e}s"];

/// The route over a task whose developer linked [`URL`], with the GitHub it reads and its clock.
struct Board {
    folder: TaskFolder,
    task: String,
    github: Arc<FakeGitHub>,
    judge: Arc<Judge>,
    clock: Arc<Hands>,
    /// The checks that `prs` reads.
    checks: Arc<HeadChecks<FakeGitHub>>,
    prs: Arc<Prs<FakeGitHub>>,
    room: Arc<Room>,
    /// Where the room's messages lie.
    _messages: TempDir,
}

impl Board {
    fn open() -> Board {
        Board::where_github(|_| {})
    }

    /// The same, once `also` changed what GitHub tells.
    fn where_github(also: impl FnOnce(&mut FakeGitHub)) -> Board {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let mut github = FakeGitHub::default();
        for (url, state, head) in [
            (URL, PrState::Open, HEAD),
            (OPEN, PrState::Open, OTHER),
            (MERGED, PrState::Merged, OTHER),
            (CLOSED, PrState::Closed, OTHER),
            (HIDDEN, PrState::Merged, OTHER),
        ] {
            let settlement = Settlement {
                state,
                title: Title {
                    text: words(url),
                    outside: url == CLOSED,
                },
                at: None,
                by: String::new(),
                base: "main".to_owned(),
                branch: "t010-board-prs".into(),
                fork: false,
                head: commit_id(head),
                size: Some(size(3)),
                commit: None,
            };
            github.settled.insert(url.to_owned(), settlement);
        }
        let red = Ci {
            failing: RED.map(String::from).into(),
            ..checks(HEAD, Some(RollupState::Failure))
        };
        github.ci = [
            (URL.to_owned(), red),
            (OPEN.to_owned(), checks(OTHER, Some(RollupState::Pending))),
        ]
        .into();
        also(&mut github);
        let github = Arc::new(github);
        let clock = Arc::new(Hands::at(AT.parse().expect("a moment")));
        let staff = Arc::new(KeptStaff::of(Arc::clone(folder.shared().reading())));
        let judge = Arc::new(Judge::sample());
        let messages = tempfile::tempdir().expect("a folder");
        let room = room(messages.path());
        let checks = Arc::new(HeadChecks::of(Arc::clone(&github), Arc::clone(&room)));
        Board {
            prs: Arc::new(Prs::of(
                staff,
                Arc::clone(&checks),
                judge.clone(),
                clock.clone(),
                Arc::clone(&room),
            )),
            checks,
            room,
            _messages: messages,
            folder,
            task,
            github,
            judge,
            clock,
        }
    }

    /// The answer to a board that draws `urls` with their titles.
    fn draw(&self, urls: &[&str]) -> Document {
        self.ask(urls, true)
    }

    /// The answer to a board that draws `urls`, with their `titles` or without.
    fn ask(&self, urls: &[&str], titles: bool) -> Document {
        let prs = urls.iter().map(|url| pr(url)).collect();
        self.prs
            .serve(Ask { prs, titles })
            .expect("the store reads")
    }

    /// [`URL`]'s task records it as merged, which GitHub still calls open.
    fn records_the_merge(&self) {
        let merged = PrSettled {
            url: pull(URL).into(),
            state: PrState::Merged,
        };
        let settled =
            self.folder
                .append(&self.task, &session("co-watch"), merged.into(), None);
        settled.expect("a settle");
    }

    /// The PRs GitHub's `batch` read last asked about since the last look; none when it was not read.
    fn asked(&self, batch: Batch) -> Option<BTreeSet<String>> {
        let mut batched = self.github.batched.lock().expect("an unpoisoned read");
        batched.remove(&batch).map(BTreeSet::from_iter)
    }

    /// GitHub announces `kind` on the task's repo, naming a PR by `number` or by `head`.
    fn hears(&self, kind: Kind, number: Option<u64>, head: Option<&str>) {
        self.prs.hear(&Board::event(kind, number, head));
    }

    /// GitHub announces that a check of the PR at `url` goes on.
    fn goes_on(&self, url: &str) {
        let PullRequestRef { repo, number } = pr(url);
        self.prs.hear(&GitHubEvent {
            repo,
            going: true,
            ..Board::event(Kind::CheckRun, Some(number), None)
        });
    }

    /// The event of `kind` on the task's repo, naming a PR by `number` or by `head`.
    fn event(kind: Kind, number: Option<u64>, head: Option<&str>) -> GitHubEvent {
        GitHubEvent {
            delivery: Some(
                "72d3162e-cc78-11e3-81ab-4c9367dc0958"
                    .parse()
                    .expect("a delivery id"),
            ),
            kind,
            repo: REPO.parse().expect("a repo"),
            number,
            head: head.map(|head| head.parse().expect("a sha")),
            outside: None,
            going: false,
            change: None,
            branch: None,
            workflow: None,
            base: None,
            draft: None,
        }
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

/// The size of a PR that changes `files` files.
fn size(files: u64) -> Size {
    Size {
        files,
        added: 0,
        removed: 0,
    }
}

/// GitHub's title of the PR at `url`: a listed task's id stands in [`OPEN`]'s, and marks a reader takes for the page's
/// own in [`CLOSED`]'s, which a stranger opened.
fn words(url: &str) -> String {
    match url {
        OPEN => "Follow T-0008".into(),
        CLOSED => "<b>Pay\u{202e}</b>\nnow".into(),
        _ => format!("The change of {url}"),
    }
}

/// [`words`] of the PR at `url` as the page may show them.
fn title(url: &str) -> Titled {
    let text = match url {
        OPEN => None,
        CLOSED => Some("<b>Pay</b> now".into()),
        _ => Some(words(url)),
    };
    let line = |text: String| -> Line {
        let sent = serde_json::to_string(&text).expect("a text prints");
        serde_json::from_str(&sent).expect("a line")
    };
    Titled {
        text: text.map(line),
        outside: url == CLOSED,
    }
}

fn standing(
    state: PrState,
    title: Option<Titled>,
    ci: Checks,
    failing: &[&str],
) -> Standing {
    Standing {
        state,
        title,
        ci,
        failing: failing.iter().map(|&name| name.to_owned()).collect(),
        since: None,
    }
}

fn set(urls: &[&str]) -> Option<BTreeSet<String>> {
    Some(urls.iter().map(|&url| url.to_owned()).collect())
}

/// Every PR of a board is in one read of GitHub, the checks in a second for the open ones alone. Break: read each PR
/// by itself, read a merged PR's checks, or drop who wrote a title.
#[test]
fn a_board_s_prs_are_read_together() {
    let board = Board::open();
    let document = board.draw(&[URL, OPEN, MERGED, CLOSED]);
    assert_eq!(
        board.asked(Batch::Settlements),
        set(&[URL, OPEN, MERGED, CLOSED])
    );
    assert_eq!(board.asked(Batch::Checks), set(&[URL, OPEN]));
    let prs = [
        (
            pr(URL),
            standing(
                PrState::Open,
                Some(title(URL)),
                Checks::Failing,
                &["Tests", "Lints"],
            ),
        ),
        (
            pr(OPEN),
            standing(PrState::Open, Some(title(OPEN)), Checks::Pending, &[]),
        ),
        (
            pr(MERGED),
            standing(PrState::Merged, Some(title(MERGED)), Checks::None, &[]),
        ),
        (
            pr(CLOSED),
            standing(PrState::Closed, Some(title(CLOSED)), Checks::None, &[]),
        ),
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
        let stands = standing(state, None, Checks::None, &[]);
        let printed = serde_json::to_string(&stands).expect("a standing prints");
        assert_eq!(
            printed,
            format!(
                r#"{{"state":"{word}","title":null,"ci":"none","failing":[],"since":null}}"#
            )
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
    board.records_the_merge();
    let document = board.ask(&[URL], false);
    assert_eq!(
        document.prs[&pr(URL)],
        standing(PrState::Merged, None, Checks::None, &[])
    );
    assert_eq!(board.asked(Batch::Settlements), None);
}

/// The title of a PR its task records as merged is read once, and its state stays the store's. Break: answer GitHub's
/// state, or leave the settled out of the read.
#[test]
fn a_settled_pr_s_title_is_read_once() {
    let board = Board::open();
    board.records_the_merge();
    let titled = standing(PrState::Merged, Some(title(URL)), Checks::None, &[]);
    assert_eq!(board.draw(&[URL]).prs[&pr(URL)], titled);
    assert_eq!(board.asked(Batch::Settlements), set(&[URL]));
    assert_eq!(board.draw(&[URL]).prs[&pr(URL)], titled);
    assert_eq!(board.asked(Batch::Settlements), None);
}

/// A settled PR whose title GitHub did not tell keeps its state, and the answer says why. Break: leave it out.
#[test]
fn a_settled_pr_stands_without_the_title_github_did_not_tell() {
    let board = Board::open();
    board.records_the_merge();
    board.fails(Batch::Settlements);
    let document = board.draw(&[URL]);
    let untitled = standing(PrState::Merged, None, Checks::None, &[]);
    assert_eq!(document.prs[&pr(URL)], untitled);
    assert!(document.failed.is_some());
}

/// A PR the page never shows is left out of an ask with titles and not read. Break: judge the title alone.
#[test]
fn a_pr_the_page_hides_is_left_out_with_its_title() {
    let board = Board::open();
    let drawn = board.draw(&[URL, HIDDEN]).prs;
    assert_eq!(drawn.keys().cloned().collect::<Vec<_>>(), [pr(URL)]);
    assert_eq!(board.asked(Batch::Settlements), set(&[URL]));
}

/// Where the page's list does not read, an ask with titles is answered as one without. Break: refuse the ask, or give
/// the titles unjudged.
#[test]
fn no_title_comes_without_the_page_s_list() {
    let board = Board::open();
    board.records_the_merge();
    board.judge.loses_the_list();
    let document = board.draw(&[URL, MERGED]);
    let untitled = standing(PrState::Merged, None, Checks::None, &[]);
    assert_eq!(
        document.prs,
        [(pr(URL), untitled.clone()), (pr(MERGED), untitled)].into()
    );
    assert_eq!(board.asked(Batch::Settlements), set(&[MERGED]));
}

/// An ask that wants no titles gets none, of any number of PRs; one that wants them of more than [`TITLES`] is
/// refused before GitHub is asked. Break: drop `titles` from the ask, or its limit.
#[test]
fn titles_come_only_when_asked_for_and_to_so_many_prs() {
    let board = Board::open();
    let untitled = standing(PrState::Open, None, Checks::Pending, &[]);
    assert_eq!(board.ask(&[OPEN], false).prs[&pr(OPEN)], untitled);
    board.asked(Batch::Settlements);
    let prs: Vec<PullRequestRef> = (1..=TITLES + 1)
        .map(|number| pr(&format!("https://github.com/ada/company/pull/{number}")))
        .collect();
    let many = Ask {
        prs: prs.clone(),
        titles: true,
    };
    let refused = board.prs.serve(many).expect_err("a refusal");
    assert!(refused.to_string().contains("at most 200"), "{refused}");
    assert_eq!(board.asked(Batch::Settlements), None);
    let untitled = Ask { prs, titles: false };
    board.prs.serve(untitled).expect("the store reads");
    assert_eq!(
        board.asked(Batch::Settlements).map(|asked| asked.len()),
        Some(TITLES + 1)
    );
}

/// The page's titles come for any number of PRs, each only where the page may show it, and none that a stranger wrote.
/// Breaks: give a stranger's title; or ask for all of them at once, which is refused.
#[test]
fn own_titles_leave_a_stranger_s_out() {
    let board = Board::open();
    let mut prs: Vec<PullRequestRef> = (1000..=1000 + TITLES as u64)
        .map(|number| pr(&format!("https://github.com/ada/company/pull/{number}")))
        .collect();
    prs.insert(0, pr(URL));
    prs.extend([OPEN, MERGED, CLOSED, HIDDEN].map(pr));
    let titles = board.prs.own_titles(&prs).expect("the store reads");
    assert_eq!(
        titles.into_keys().collect::<BTreeSet<_>>(),
        [URL, MERGED].map(pr).into()
    );
}

/// The size of an open PR is the one at its newest head, and that of a merged one stands from the read of its title on,
/// which the page is told of. Breaks: keep the size of the first head, also where the checks told of one before the merge;
/// or tell the page nothing of a merged PR's.
#[test]
fn a_size_is_that_of_the_newest_head() {
    let board = Board::where_github(|github| {
        let before = checks(OTHER, Some(RollupState::Success));
        github.ci.insert(MERGED.to_owned(), before);
    });
    let sized = |url: &str| board.prs.size(&pr(url));
    assert_eq!([URL, MERGED, HIDDEN].map(sized), [None; 3]);
    let read = board
        .checks
        .read(&[pr(MERGED)], AT.parse().expect("a moment"));
    read.expect("the checks");
    assert_eq!(sized(MERGED), Some(size(0)));
    let moves = || board.room.moves(Part::Prs);
    let before = moves();
    board.draw(&[URL, MERGED]);
    assert_eq!(
        [URL, MERGED, HIDDEN].map(sized),
        [Some(size(0)), Some(size(3)), None]
    );
    assert!(moves() > before);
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

/// An event on a PR has the next ask read that PR alone, by its number or, for a check no PR is named of, by its head.
/// Only the PR's own event has its state read, one of CI has the checks alone. Each such event moves the room's mark of
/// the PRs once. Break: drop either from `Prs::hear`, or read all of the PR at each event.
#[test]
fn an_event_has_the_next_ask_read_the_pr_it_names() {
    let board = Board::open();
    board.draw(&[URL, OPEN, MERGED]);
    let number = Some(pr(URL).number);
    for (kind, number, head, state) in [
        (Kind::PullRequest, number, None, set(&[URL])),
        (Kind::CheckSuite, number, None, None),
        (Kind::CheckRun, None, Some(HEAD), None),
    ] {
        board.asked(Batch::Settlements);
        board.asked(Batch::Checks);
        let moves = board.room.moves(Part::Prs);
        board.hears(kind, number, head);
        assert_eq!(board.room.moves(Part::Prs), moves + 1, "{kind}");
        board.draw(&[URL, OPEN, MERGED]);
        assert_eq!(board.asked(Batch::Settlements), state, "{kind}");
        assert_eq!(board.asked(Batch::Checks), set(&[URL]), "{kind}");
        board.draw(&[URL, OPEN, MERGED]);
        assert_eq!(board.asked(Batch::Settlements), None, "{kind}, heard once");
        assert_eq!(board.asked(Batch::Checks), None, "{kind}, heard once");
    }
}

/// CI that ended after a PR was read is told with the title GitHub gave before. Break: answer a read of the checks
/// without what stands of the PR.
#[test]
fn a_read_of_the_checks_alone_keeps_the_title() {
    let board = Board::open();
    let before = standing(
        PrState::Open,
        Some(title(URL)),
        Checks::Failing,
        &["Tests", "Lints"],
    );
    assert_eq!(board.draw(&[URL]).prs[&pr(URL)], before);
    board.hears(Kind::CheckSuite, None, Some(HEAD));
    assert_eq!(board.draw(&[URL]).prs[&pr(URL)], before);
}

/// CI that goes on moves a PR whose checks had ended and no other: one still pending, or one not open, reads nothing.
/// Break: take each start of a job for news.
#[test]
fn ci_that_goes_on_has_only_ended_checks_read_again() {
    let board = Board::open();
    board.draw(&[URL, OPEN, MERGED]);
    board.asked(Batch::Checks);
    let drawn = board.room.moves(Part::Prs);
    for url in [URL, OPEN, MERGED] {
        board.goes_on(url);
    }
    assert_eq!(board.room.moves(Part::Prs), drawn + 1);
    board.draw(&[URL, OPEN, MERGED]);
    assert_eq!(board.asked(Batch::Checks), set(&[URL]));
}

/// An event that moves neither a PR's state nor its checks, a workflow's run among them, or names another PR, a head of
/// another repository or nothing, reads nothing. Break: mark every PR on any event.
#[test]
fn an_event_that_moves_no_pr_of_the_board_reads_nothing() {
    let board = Board::open();
    board.draw(&[URL, OPEN]);
    board.asked(Batch::Settlements);
    board.hears(Kind::IssueComment, Some(pr(URL).number), None);
    board.hears(Kind::PullRequestReview, Some(pr(URL).number), Some(HEAD));
    board.hears(Kind::PullRequest, Some(pr(OPEN).number), None);
    board.hears(Kind::WorkflowRun, None, Some(HEAD));
    board.hears(Kind::CheckSuite, None, Some(OTHER));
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
        assert!(kept.failed.is_some());
        let failed = board
            .ask(&[URL, OPEN], false)
            .failed
            .expect("why GitHub did not answer");
        assert!(failed.contains("HTTP 502"), "{failed}");

        board.asked(Batch::Settlements);
        assert_eq!(
            board.draw(&[URL, OPEN]).prs,
            kept.prs,
            "asked again only when due"
        );
        assert_eq!(board.asked(Batch::Settlements), None);
        board.clock.pass(PERIOD);
        assert_eq!(board.draw(&[URL, OPEN]), told, "{batch:?}");
    }
}

/// A read that ran past its deadline over a hidden PR too is told to the page without that PR. Break: give the page
/// GitHub's own words.
#[test]
fn a_failed_read_names_no_hidden_pr_to_the_page() {
    let folder = TaskFolder::open();
    let script = ScriptedGh::new(&[Answer::hung(30)]);
    let gh = script.gh().with_deadline(Duration::from_millis(300));
    let clock = Arc::new(Hands::at(AT.parse().expect("a moment")));
    let staff = Arc::new(KeptStaff::of(Arc::clone(folder.shared().reading())));
    let messages = tempfile::tempdir().expect("a folder");
    let room = room(messages.path());
    let checks = Arc::new(HeadChecks::of(Arc::new(gh), Arc::clone(&room)));
    let prs = Prs::of(staff, checks, Arc::new(Judge::sample()), clock, room);
    let board = Ask {
        prs: vec![pr(OPEN), pr(HIDDEN)],
        titles: false,
    };
    prs.serve(board).expect("an answer");
    let page = Ask {
        prs: vec![pr(OPEN)],
        titles: true,
    };
    let failed = prs.serve(page).expect("an answer").failed;
    assert_eq!(failed.as_deref(), Some("GitHub did not answer"));
}

/// The page gets a failed check's name as it gets a title, and a board without titles as GitHub wrote it. Break: give
/// the page the names unjudged, or without its list.
#[test]
fn the_page_gets_only_the_checks_names_it_may_show() {
    let board = Board::open();
    assert_eq!(board.draw(&[URL]).prs[&pr(URL)].failing, ["Tests", "Lints"]);
    assert_eq!(board.ask(&[URL], false).prs[&pr(URL)].failing, RED);
    board.judge.loses_the_list();
    let unjudged = &board.draw(&[URL]).prs[&pr(URL)];
    assert_eq!((unjudged.ci, unjudged.failing.len()), (Checks::Failing, 0));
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

/// Break: ask for the checks of a PR no longer open, which then stands as open again.
#[test]
fn ci_heard_while_the_merge_is_read_opens_nothing_again() {
    let board = Board::open();
    let opened = Settlement {
        state: PrState::Open,
        ..board.github.settled[MERGED].clone()
    };
    *board.github.settled_first.lock().expect("a lock") =
        Some([(MERGED.to_owned(), opened)].into());
    assert_eq!(board.draw(&[MERGED]).prs[&pr(MERGED)].state, PrState::Open);
    let number = Some(pr(MERGED).number);
    board.hears(Kind::PullRequest, number, None);
    let prs = Arc::clone(&board.prs);
    let ends = Board::event(Kind::CheckSuite, number, None);
    *board.github.while_settling.lock().expect("a lock") =
        Some(Box::new(move || prs.hear(&ends)));
    assert_eq!(
        board.draw(&[MERGED]).prs[&pr(MERGED)].state,
        PrState::Merged
    );
    assert_eq!(
        board.draw(&[MERGED]).prs[&pr(MERGED)].state,
        PrState::Merged
    );
}

/// Break: fail the read of the whole board for one account whose limit is used up.
#[test]
fn a_paused_account_leaves_the_rest_of_the_board_told() {
    let board = Board::where_github(|github| {
        github.paused.insert("acme-labs".to_owned());
    });
    let document = board.draw(&[URL, OPEN]);
    assert_eq!(document.prs.keys().collect::<Vec<_>>(), [&pr(URL)]);
    assert_eq!(document.prs[&pr(URL)].ci, Checks::Failing);
    assert!(
        document.failed.is_some(),
        "the page says that one was not read"
    );
}
