//! What the daemon keeps of GitHub for `co needs`: what a look reads, and when it reads it again.

use co_fixtures::github::APP_LOGIN;
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Body,
    Build,
    Config,
    Decision,
    PrState,
    Verdict,
};
use co_fixtures::{
    github::{
        ALL_METHODS,
        Batch,
        FakeGitHub,
    },
    pr,
    tasks::{
        AT,
        TaskFolder,
        commit_id,
        linked,
        pull,
        session,
        subject,
        verdict_of,
    },
};
use co_github::{
    Association,
    Login,
    MergeState,
    MergeStatus,
    ReviewDecision,
    SearchHit,
    SearchKind,
    github::pull_request::Account,
};
use co_ledger::needs::NeedsError;
use co_messages::messages::room::Room;
use co_watch::{
    event::GitHubEvent,
    hook::Kind,
    prs::Hears as _,
    standings::OpenRequests,
    waiting::{
        Outside,
        Waiting,
    },
};
use jiff::SignedDuration;

/// A request of ours that GitHub reports approved and no task links.
const APPROVED: &str = pr!(40);

struct Case {
    folder: TaskFolder,
    /// The id of its one task.
    task: String,
    config: Config,
    github: FakeGitHub,
    waiting: Waiting,
}

impl Case {
    fn new() -> Case {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let mut github = FakeGitHub::new();
        for flag in [
            format!("--author={APP_LOGIN}"),
            "--review=approved".to_owned(),
        ] {
            let at = AT.parse().expect("a time");
            let hit = SearchHit {
                url: APPROVED.to_owned(),
                title: "The menu".to_owned(),
                author: Account {
                    login: Login::from(APP_LOGIN),
                },
                author_association: Association::Member,
                created_at: at,
                updated_at: at,
                labels: Vec::new(),
                assignees: Vec::new(),
                is_draft: false,
            };
            github.found.insert((SearchKind::Prs, flag), vec![hit]);
        }
        let room = Arc::new(Room::opening());
        Case {
            folder,
            task,
            config: Config::load(&Build::compiled()).expect("the build's tables"),
            github,
            waiting: Waiting::of(
                &["ada"],
                Arc::clone(&room),
                Arc::new(OpenRequests::of(room)),
            ),
        }
    }

    fn tries(&self) -> Result<(), NeedsError> {
        self.waiting.look(Outside {
            store: self.folder.store().reading(),
            merge: &self.config.approvals.merge,
            github: &self.github,
        })
    }

    /// The calls of one look, by the read's name.
    fn look(&self) -> BTreeMap<&'static str, usize> {
        self.tries().expect("a look");
        self.calls()
    }

    fn calls(&self) -> BTreeMap<&'static str, usize> {
        let calls = self.github.take_calls().into_iter();
        calls.map(|(read, called)| (read, called.calls)).collect()
    }

    /// The links under Merge.
    fn to_merge(&self) -> Result<Vec<String>, NeedsError> {
        let needs = self.waiting.needs(self.folder.store().reading())?;
        Ok(needs.merge.into_iter().map(|item| item.url).collect())
    }

    fn hears(&self, kind: Kind, going: bool) {
        self.waiting.hear(&GitHubEvent {
            going,
            kind,
            ..GitHubEvent::merged(&pull(APPROVED), &commit_id("aa"))
        });
    }

    fn passes(&self, seconds: i64) {
        self.folder.clock().pass(SignedDuration::from_secs(seconds));
    }
}

/// An open, approved request that merges as `status` says.
fn told(status: MergeStatus) -> MergeState {
    MergeState {
        state: PrState::Open,
        status,
        decision: Some(ReviewDecision::Approved),
        rebaseable: true,
        stacked_on: None,
        into_default: true,
        methods: ALL_METHODS,
        by_itself: false,
        landed: None,
        vetoers: Vec::new(),
    }
}

/// Breaks: answer an empty board before GitHub told anything; ask GitHub for an answer, or again at a look when nothing
/// moved; or ask at each look for what GitHub had no word on, as here.
#[test]
fn an_answer_comes_from_what_the_last_look_read() {
    let case = Case::new();
    assert!(matches!(case.to_merge(), Err(NeedsError::Untold)));
    assert_eq!(
        case.look(),
        BTreeMap::from([("activity", 1), ("merge_states", 1), ("search", 5)])
    );
    assert_eq!(case.to_merge().expect("the board"), [APPROVED]);
    assert_eq!(case.calls(), BTreeMap::new());
    assert_eq!(case.look(), BTreeMap::new());
}

/// Breaks: keep the merge state of a request once a check of its repository ended; read more than that for it; look for a
/// run that goes on; keep what was written on a request that an event names; or search at each event, or not a minute later.
#[test]
fn an_event_has_what_it_moved_read_again() {
    let case = Case::new();
    case.look();

    case.hears(Kind::CheckSuite, true);
    assert_eq!(case.look(), BTreeMap::new());

    let mut elsewhere = GitHubEvent::merged(&pull(pr!(41)), &commit_id("aa"));
    elsewhere.kind = Kind::CheckSuite;
    case.waiting.hear(&elsewhere);
    assert_eq!(case.look(), BTreeMap::from([("merge_states", 1)]));

    case.passes(30);
    case.hears(Kind::PullRequestReview, false);
    let named = BTreeMap::from([("activity", 1), ("merge_states", 1)]);
    assert_eq!(case.look(), named);
    case.passes(29);
    assert_eq!(case.look(), BTreeMap::new());
    case.passes(1);
    assert_eq!(case.look(), BTreeMap::from([("search", 5)]));
}

/// Breaks: keep a merge state that GitHub was still working out until an event or five minutes, in the look or in the wait
/// for it; or ask on once it is told.
#[test]
fn a_merge_state_still_worked_out_is_asked_for_at_the_next_look() {
    let mut case = Case::new();
    case.github
        .merge_state
        .insert(APPROVED.to_owned(), told(MergeStatus::Unknown));
    case.look();
    assert_eq!(case.waiting.rest(), Duration::from_secs(15));
    let again = BTreeMap::from([("merge_states", 1)]);
    assert_eq!(case.look(), again);
    case.github
        .merge_state
        .insert(APPROVED.to_owned(), told(MergeStatus::Clean));
    assert_eq!(case.look(), again);
    assert_eq!(case.waiting.rest(), Duration::from_secs(300));
    assert_eq!(case.look(), BTreeMap::new());
}

/// Break: keep what no event ever named, as in a repository that tells of none.
#[test]
fn all_is_read_again_after_five_minutes() {
    let case = Case::new();
    let first = case.look();
    case.passes(299);
    assert_eq!(case.look(), BTreeMap::new());
    case.passes(1);
    assert_eq!(case.look(), first);
}

/// Breaks: take a request that a used-up limit left unread for one that is gone; answer from memory without its name; or
/// not ask for it again at the next look.
#[test]
fn what_a_used_up_limit_left_unread_is_named_and_asked_for_again() {
    let mut case = Case::new();
    let account = pull(APPROVED).repo.owner().to_owned();
    case.github.paused.insert(account.clone());
    case.look();
    let board = |case: &Case| {
        case.waiting
            .needs(case.folder.store().reading())
            .expect("the board")
    };
    assert_eq!(board(&case).unread, [pull(APPROVED)].into());
    assert_eq!(case.calls(), BTreeMap::new());

    case.github.paused.remove(&account);
    assert_eq!(
        case.look(),
        BTreeMap::from([("activity", 1), ("merge_states", 1)])
    );
    assert_eq!(board(&case).unread, [].into());
    assert_eq!(case.to_merge().expect("the board"), [APPROVED]);
}

/// Breaks: answer without what a look took out to read again, and did not get; or pass the last board off as the present
/// one while GitHub fails for ten minutes.
#[test]
fn a_failed_look_leaves_the_last_board_for_ten_minutes() {
    let mut case = Case::new();
    let conflicted = told(MergeStatus::Dirty);
    case.github
        .merge_state
        .insert(APPROVED.to_owned(), conflicted);
    case.look();
    let merge = |case: &Case| {
        let needs = case.waiting.needs(case.folder.store().reading());
        needs.map(|needs| needs.merge)
    };
    let before = merge(&case).expect("the board");

    case.github.failing.insert(Batch::MergeStates);
    case.passes(599);
    assert!(case.tries().is_err());
    assert_eq!(case.waiting.rest(), Duration::from_secs(60));
    assert_eq!(merge(&case).expect("the board"), before);
    case.passes(1);
    assert!(matches!(merge(&case), Err(NeedsError::Behind(_))));

    case.github.failing.clear();
    case.look();
    assert_eq!(merge(&case).expect("the board"), before);
}

/// Break: search again for an event of an account that no search reads.
#[test]
fn an_event_elsewhere_brings_no_search() {
    let case = Case::new();
    case.look();
    let elsewhere = pull("https://github.com/acme-labs/lamps/pull/3");
    let mut event = GitHubEvent::merged(&elsewhere, &commit_id("aa"));
    event.kind = Kind::PullRequestReview;
    case.waiting.hear(&event);
    case.passes(60);
    assert_eq!(case.look(), BTreeMap::new());
}

/// Breaks: leave out, without its name, a request that came to its merge turn since the last look; or one whose approves
/// say something else since then, on which hangs who merges it; or one that
/// waits for its lead since then.
#[test]
fn a_request_approved_since_the_last_look_is_named_as_unread() {
    let mut case = Case::new();
    case.github
        .files
        .insert(APPROVED.to_owned(), vec!["menu.md".to_owned()]);
    let write = |key: &str, body: Body, text| {
        let member = session(&format!("local_{key}"));
        case.folder
            .append(&case.task, &member, body, text)
            .expect("an entry");
    };
    write("developer", linked(APPROVED), None);
    case.look();
    let unread = || {
        let board = case.waiting.needs(case.folder.store().reading());
        board.expect("the board").unread
    };
    assert_eq!(unread(), [].into());

    let approve = |key, role, checks| {
        let verdict = Verdict {
            subject: subject(APPROVED).into(),
            required: [vec!["developer".to_owned()]].into(),
            checks,
            ..verdict_of(role, Decision::Approve)
        };
        write(key, verdict.into(), Some("verdict"));
    };
    for (key, role) in [
        ("developer", "developer"),
        ("peer", "developer"),
        ("security-auditor", "security-auditor"),
        ("team-lead", "team-lead"),
    ] {
        approve(key, role, Vec::new());
    }
    assert_eq!(unread(), [pull(APPROVED)].into());
    case.look();
    assert_eq!(unread(), [].into());

    approve(
        "security-auditor",
        "security-auditor",
        vec!["not-critical".into()],
    );
    assert_eq!(unread(), [pull(APPROVED)].into());

    // It waits for its team lead once that one had half an hour.
    case.passes(30 * 60 - 1);
    case.look();
    assert_eq!(unread(), [].into());
    case.passes(1);
    assert_eq!(unread(), [pull(APPROVED)].into());
}
