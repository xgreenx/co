//! The calls for a request that is to merge by a decision of the owner: who says whether its words cover the change.

use std::sync::{
    Arc,
    Mutex,
    atomic::{
        AtomicBool,
        Ordering::Relaxed,
    },
};

use co_core::{
    Decision,
    DecisionId,
    MergesWithoutOwner,
    PrDecided,
    PrOutside,
    Presence,
    PullRequestRef,
    Refusal,
    Repo,
    StaffLimits,
    Verdict,
    VersionMove,
    VersionTried,
    WATCHER,
};
use co_fixtures::{
    github::{
        Batch,
        FakeGitHub,
    },
    settings::configured,
    tasks::{
        HEAD,
        URL,
        commit_id,
        pull,
        verdict_of,
    },
};
use co_github::{
    Commit,
    FileDiff,
    GitHubError,
    Proof,
};
use co_store::task::{
    Pin,
    Proven,
};
use co_watch::{
    duty::Duty as _,
    unsaid::KnowsYes,
};

use crate::calls::{
    ARCHITECT,
    AUTHOR,
    DRAFT,
    FIRST,
    LEAD,
    NEXT,
    READY,
    Seats,
    Told,
};

const AUDITOR: &str = "local_auditor";
/// A file whose change is the owner's to merge, and one that is the company's once an auditor says `not-critical`.
const OWNERS: &str = "CODEOWNERS";
const ASKED: &str = ".github/dependabot.yml";

/// Whether a named decision waits for those who say that it covers the change, as the store would tell; and whether each
/// change is the proven move of a pinned line.
#[derive(Clone)]
pub(crate) struct Asks {
    covers: Arc<Mutex<Option<bool>>>,
    ended: Arc<AtomicBool>,
    proven: Arc<AtomicBool>,
}

impl Asks {
    pub(crate) fn of(asks: bool) -> Asks {
        Asks {
            covers: Arc::new(Mutex::new(Some(asks))),
            ended: Arc::default(),
            proven: Arc::default(),
        }
    }

    /// It says `asks` from now on; none where it does not read.
    pub(crate) fn set(&self, asks: Option<bool>) {
        *self.covers.lock().unwrap() = asks;
    }

    /// The named decision ended: it holds for no request.
    pub(crate) fn end(&self) {
        self.ended.store(true, Relaxed);
        self.set(Some(false));
    }
}

impl KnowsYes for Asks {
    fn asks_covers(&self, _: &PullRequestRef, _: DecisionId) -> Result<bool, Refusal> {
        let asks = *self.covers.lock().unwrap();
        asks.ok_or_else(|| Refusal::new("the log does not read"))
    }

    fn holds(&self, pr: &PullRequestRef, id: DecisionId) -> Result<bool, Refusal> {
        self.asks_covers(pr, id)?;
        Ok(!self.ended.load(Relaxed))
    }

    fn pin(&self, repo: &Repo, files: &[FileDiff]) -> Result<Pin, GitHubError> {
        Ok(match self.proven.load(Relaxed) {
            true => Pin::Proven(Proven {
                path: files[0].filename.clone(),
                key: "rev".to_owned(),
                from: commit_id(HEAD),
                commit: Commit {
                    repo: repo.clone(),
                    rev: commit_id(NEXT),
                },
                proof: Proof::Main,
                groups: vec![vec!["developer".to_owned()]],
            }),
            false => Pin::Not,
        })
    }
}

/// PR 9, which changes `file`, with an architect and a security auditor at rest, and what its named decision asks.
fn seats_of(file: &'static str) -> (Seats, Asks) {
    let mut seats = Seats::of(Told { file, ..READY });
    seats.desk.hire(AUDITOR, "dry-auditor", "security-auditor");
    seats.is(AUDITOR, "security-auditor", Presence::Idle);
    let asks = Asks::of(true);
    seats.duty.yes = Arc::new(asks.clone());
    (seats, asks)
}

impl Seats {
    /// The author names `id` as the decision that the request is to merge by.
    fn names(&self, id: &str) {
        let decided = PrDecided {
            url: pull(URL).into(),
            decision: id.parse().unwrap(),
        };
        self.write(AUTHOR, decided);
    }

    /// `by` approves the commit `sha` in `role` with `checks`.
    fn approves(&self, by: &str, role: &str, sha: &str, checks: &[&str]) {
        let verdict = Verdict {
            sha: Some(commit_id(sha)),
            checks: checks.iter().map(|&check| check.to_owned()).collect(),
            ..verdict_of(role, Decision::Approve)
        };
        self.write(by, verdict);
    }

    /// The roles of the open seats after a turn, but for the two that every request calls.
    fn beside(&mut self) -> Vec<String> {
        self.turn();
        let followed = self.duty.board.seats(&pull(URL)).unwrap();
        let roles = followed.seats.into_iter().flat_map(|seat| seat.group);
        roles
            .filter(|role| !["developer", "team-lead"].contains(&role.as_str()))
            .collect()
    }
}

const BOTH: [&str; 2] = ["architect", "security-auditor"];
const COVERS: &[&str] = &["covers:P-0001"];

/// Breaks: leave the two to be called by hand; call them again at each pass; or call them without the decision and the
/// check that the merge asks of them.
#[test]
fn a_merge_by_the_owners_decision_calls_an_architect_and_an_auditor() {
    let (mut seats, _) = seats_of(OWNERS);
    seats.names("P-0001");
    let calls = seats.turn();
    let to: Vec<&str> = calls.iter().map(|(to, _)| to.as_str()).collect();
    assert_eq!(to, [ARCHITECT, AUDITOR, FIRST, LEAD]);
    for member in [ARCHITECT, AUDITOR] {
        let ask = seats.take(member, Some(URL)).unwrap();
        assert!(ask.contains("`co decision show P-0001`"), "{ask}");
        assert!(ask.contains("`--checks covers:P-0001`"), "{ask}");
    }
    let ask = seats.take(FIRST, Some(URL)).unwrap();
    assert!(!ask.contains("covers:"), "{ask}");
    assert_eq!(seats.called(), Vec::<String>::new());

    seats.approves(ARCHITECT, "architect", HEAD, COVERS);
    assert_eq!(seats.beside(), ["security-auditor"]);
    seats.approves(AUDITOR, "security-auditor", HEAD, COVERS);
    assert_eq!(seats.beside(), [""; 0]);
}

/// Breaks, each in turn: call the two where no decision is named; where the merge is the company's; or for a request
/// that its author from outside merges.
#[test]
fn no_other_merge_calls_the_two() {
    let (mut unnamed, _) = seats_of(OWNERS);
    assert_eq!(unnamed.beside(), [""; 0]);

    let (mut ours, _) = seats_of(READY.file);
    ours.names("P-0001");
    assert_eq!(ours.beside(), [""; 0]);

    let (mut outside, _) = seats_of(OWNERS);
    outside.github(Told {
        by: Some("grace"),
        file: OWNERS,
        ..READY
    });
    let opened = PrOutside {
        url: pull(URL),
        author: "grace".to_owned(),
    };
    outside.write(WATCHER, opened);
    outside.names("P-0001");
    assert_eq!(outside.beside(), [""; 0]);
}

/// Breaks, each in turn: call the two for a decision that links the request, or ended; look at it again only once the
/// task has an event; or take the calls back where the decisions do not read for a moment.
#[test]
fn the_two_are_called_while_the_decision_asks_for_them() {
    let (mut seats, asks) = seats_of(OWNERS);
    asks.set(Some(false));
    seats.names("P-0001");
    assert_eq!(seats.beside(), [""; 0]);
    asks.set(Some(true));
    assert_eq!(seats.beside(), BOTH);
    asks.set(None);
    assert_eq!(seats.beside(), BOTH);
    asks.set(Some(false));
    assert_eq!(seats.beside(), [""; 0]);
}

/// Breaks: count what they said of an older commit, whose merge the owner's words may have covered and the new one's not.
#[test]
fn a_new_commit_opens_both_seats_again() {
    let (mut seats, _) = seats_of(OWNERS);
    seats.names("P-0001");
    seats.approves(ARCHITECT, "architect", HEAD, COVERS);
    seats.approves(AUDITOR, "security-auditor", HEAD, COVERS);
    assert_eq!(seats.beside(), [""; 0]);
    seats.github(Told {
        sha: NEXT,
        file: OWNERS,
        ..READY
    });
    assert_eq!(seats.beside(), BOTH);
}

/// Breaks: take an approve that names another decision for a word on this one.
#[test]
fn two_who_name_different_decisions_leave_one_seat_open() {
    let (mut seats, _) = seats_of(OWNERS);
    seats.names("P-0001");
    seats.approves(ARCHITECT, "architect", HEAD, COVERS);
    seats.approves(AUDITOR, "security-auditor", HEAD, &["covers:P-0002"]);
    assert_eq!(seats.beside(), ["security-auditor"]);
}

/// Breaks, each in turn: take an approve without a word on the decision for a no; ask again after a no at the same commit;
/// or let a no to one decision answer for the next.
#[test]
fn an_approve_leaves_the_seat_open_until_it_says_yes_or_no() {
    let (mut seats, _) = seats_of(OWNERS);
    seats.approves(ARCHITECT, "architect", HEAD, &[]);
    seats.names("P-0001");
    let calls = seats.turn();
    let ask = calls.iter().find(|(to, _)| to == ARCHITECT).unwrap();
    assert!(
        ask.1
            .contains("waits for your word on the decision it is to merge by"),
        "{}",
        ask.1
    );
    assert!(ask.1.contains("`--checks not-covered:P-0001`"), "{}", ask.1);
    assert!(!ask.1.contains("older commit"), "{}", ask.1);

    seats.approves(ARCHITECT, "architect", HEAD, &[]);
    assert_eq!(seats.beside(), BOTH);
    seats.approves(ARCHITECT, "architect", HEAD, &["not-covered:P-0001"]);
    assert_eq!(seats.beside(), ["security-auditor"]);
    seats.names("P-0002");
    assert_eq!(seats.beside(), BOTH);
}

/// Breaks, each in turn: call the two before the auditor said whether the merge is the company's; or never after an
/// approve that does not say so.
#[test]
fn a_merge_that_a_check_may_give_to_the_company_waits_for_it() {
    let (mut let_go, _) = seats_of(ASKED);
    let_go.names("P-0001");
    assert_eq!(let_go.beside(), ["security-auditor"]);
    let_go.approves(AUDITOR, "security-auditor", HEAD, &["not-critical"]);
    assert_eq!(let_go.beside(), [""; 0]);

    let (mut kept, _) = seats_of(ASKED);
    kept.names("P-0001");
    kept.approves(AUDITOR, "security-auditor", HEAD, COVERS);
    assert_eq!(kept.beside(), ["architect"]);
}

/// Breaks: take the approve of an older commit for the auditor's word on this one, which the merge does not; or call the
/// auditor again once they said it here.
#[test]
fn a_push_after_the_auditors_word_calls_the_auditor_again() {
    let (mut seats, _) = seats_of(ASKED);
    seats.approves(AUDITOR, "security-auditor", HEAD, &["not-critical"]);
    assert_eq!(seats.beside(), [""; 0]);
    seats.github(Told {
        sha: NEXT,
        file: ASKED,
        ..READY
    });
    assert_eq!(seats.beside(), ["security-auditor"]);
    seats.approves(AUDITOR, "security-auditor", NEXT, &["not-critical"]);
    assert_eq!(seats.beside(), [""; 0]);
}

/// Break: go by the table alone, which leaves the move to the owner.
#[test]
fn a_proven_move_of_a_pinned_line_calls_nobody_on_the_decision_it_names() {
    let (mut seats, asks) = seats_of(ASKED);
    seats.names("P-0001");
    seats.approves(AUDITOR, "security-auditor", HEAD, &[]);
    asks.proven.store(true, Relaxed);
    assert_eq!(seats.beside(), [""; 0]);

    let (mut unproven, _) = seats_of(ASKED);
    unproven.names("P-0001");
    unproven.approves(AUDITOR, "security-auditor", HEAD, &[]);
    assert_eq!(unproven.beside(), BOTH);
}

/// Breaks: wait for the check on one path while another is the owner's whatever it says.
#[test]
fn a_path_that_no_check_lets_go_calls_the_two_at_once() {
    let (mut seats, _) = seats_of(ASKED);
    let mut github = FakeGitHub::from(Told {
        file: ASKED,
        ..READY
    });
    let files = github.files.get_mut(URL).unwrap();
    files.push(OWNERS.to_owned());
    seats.reads(Arc::new(github));
    seats.names("P-0001");
    assert_eq!(seats.beside(), BOTH);
}

/// Breaks: open a second seat for a role that reviews the request anyway, which then answers twice.
#[test]
fn one_seat_holds_the_review_and_the_word_on_the_decision() {
    let (mut seats, _) = seats_of("build/routing.toml");
    let mut github = FakeGitHub::from(Told {
        file: "build/routing.toml",
        ..READY
    });
    let files = github.files.get_mut(URL).unwrap();
    files.push(OWNERS.to_owned());
    seats.reads(Arc::new(github));
    seats.names("P-0001");
    let mut open = seats.beside();
    open.sort();
    assert_eq!(open, BOTH);
    let ask = seats.take(ARCHITECT, Some(URL)).unwrap();
    assert!(ask.contains("`--checks covers:P-0001`"), "{ask}");
}

/// Breaks: call another architect while the author has to answer the changes that one asks for.
#[test]
fn who_asks_for_changes_is_waited_for_by_nobody() {
    let (mut seats, _) = seats_of(OWNERS);
    seats.names("P-0001");
    seats.verdict(ARCHITECT, "architect", Decision::Changes);
    assert_eq!(seats.beside(), ["security-auditor"]);
}

/// Breaks: judge by the files alone, and the two are called for no merge of a task that asks the owner about each.
#[test]
fn a_task_that_asks_the_owner_about_each_merge_calls_the_two() {
    let (mut seats, _) = seats_of(READY.file);
    let asks = MergesWithoutOwner {
        on: false,
        decision: None,
        word: None,
    };
    seats.write(LEAD, asks);
    seats.names("P-0001");
    assert_eq!(seats.beside(), BOTH);
}

/// Breaks: ask for a word on a change that is a design and a draft still.
#[test]
fn a_design_that_is_a_draft_calls_its_designers_alone() {
    let (mut seats, _) = seats_of(OWNERS);
    seats.github(Told {
        file: OWNERS,
        ..DRAFT
    });
    seats.calls_designer("architect");
    seats.names("P-0001");
    assert_eq!(seats.beside(), ["architect"]);
}

/// Breaks: wait for the next event or the next hour where GitHub did not tell which verdicts count.
#[test]
fn a_request_whose_reviews_did_not_read_is_read_again_in_five_minutes() {
    let (mut seats, _) = seats_of(OWNERS);
    seats.approves(FIRST, "developer", HEAD, &[]);
    let mut github = FakeGitHub::from(Told {
        sha: NEXT,
        file: OWNERS,
        ..READY
    });
    // The parents come with the ends of all requests, and by a question of their own where those fail.
    github.failing.insert(Batch::Tips);
    github.parents_fail = true;
    seats.reads(Arc::new(github));
    seats.called();
    let next = seats.duty.next("2026-12-17T10:05:00Z".parse().unwrap());
    assert_eq!(next, Some("2026-12-17T10:10:00Z".parse().unwrap()));
}

/// Breaks: write the word on a decision down as a review, and the conversation of the review stands for it; or call the review
/// itself a word on the decision.
#[test]
fn who_is_asked_for_the_decision_alone_takes_that_and_no_review() {
    let (mut seats, _) = seats_of(OWNERS);
    seats.names("P-0001");
    seats.approves(ARCHITECT, "architect", HEAD, &[]);
    seats.turn();
    let action = |member| {
        let taken = seats.taken(member, Some(URL)).expect("a seat");
        taken.action.expect("an action").to_string()
    };
    assert_eq!(action(ARCHITECT), "architect/cover/ada/company#9");
    assert_eq!(action(AUDITOR), "security-auditor/review/ada/company#9");
}

/// Breaks: call the reviewers that its paths ask for, or the auditor whose check they ask for; or call nobody once its head
/// moved on from the one that was tried, or a fact failed.
#[test]
fn a_tried_version_calls_nobody_at_the_commit_that_was_tried() {
    let tried = |head: &str| VersionTried {
        url: pull(URL).into(),
        head: commit_id(head),
        moves: VersionMove {
            of: "acme/co".parse().unwrap(),
            from: commit_id(HEAD),
            to: commit_id(NEXT),
            back: false,
        },
        fails: None,
    };
    let taking = || {
        let (mut seats, _) = seats_of(ASKED);
        let mut config = seats.duty.settings.now().config.clone();
        let repo = pull(URL).repo;
        config.approvals.merge.unreviewed_versions.push(repo);
        seats.duty.settings = configured(config, StaffLimits::default());
        seats
    };
    let mut seats = taking();
    seats.write(WATCHER, tried(HEAD));
    assert!(seats.turn().is_empty());
    assert!(
        seats
            .duty
            .board
            .seats(&pull(URL))
            .is_none_or(|followed| followed.seats.is_empty())
    );
    let failed = VersionTried {
        fails: Some("it is not ahead".to_owned()),
        ..tried(HEAD)
    };
    seats.write(WATCHER, failed);
    assert!(!seats.turn().is_empty());

    let mut moved = taking();
    moved.write(WATCHER, tried(NEXT));
    assert!(!moved.turn().is_empty());
}
