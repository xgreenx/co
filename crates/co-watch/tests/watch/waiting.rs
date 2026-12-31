//! What the daemon keeps of GitHub for `co needs`: what a look reads, and when it reads it again.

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
    StaffLimits,
    Verdict,
};
use co_fixtures::{
    github::{
        ALL_METHODS,
        APP_LOGIN,
        Batch,
        FakeGitHub,
        app,
        ci_at,
    },
    pr,
    settings::configured,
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
    Activity,
    Association,
    Carry,
    GitHub as _,
    KeptCarry,
    Known,
    Login,
    MergeState,
    MergeStatus,
    ReviewDecision,
    RollupState,
    STANDS,
    SearchHit,
    SearchKind,
    github::pull_request::Account,
};
use co_ledger::needs::NeedsError;
use co_messages::messages::room::Room;
use co_store::task::KeptFiles;
use co_watch::{
    event::GitHubEvent,
    hook::Kind,
    prs::Hears as _,
    standings::{
        OpenRequests,
        RequestSources,
    },
    waiting::{
        Outside,
        Waiting,
    },
};
use jiff::SignedDuration;
use tempfile::TempDir;

use crate::moves::mailroom;

/// A request of ours that GitHub reports approved and no task links.
const APPROVED: &str = pr!(40);

/// A merge table by which the owner merges everything.
const OWNED: &str = r#"
opener = { "*" = "app" }
merger = { "*" = "owner" }
method = { "*" = "rebase" }
retargeter = { "*" = "app" }
"#;

struct Case {
    folder: TaskFolder,
    /// The id of its one task.
    task: String,
    config: Config,
    github: FakeGitHub,
    waiting: Waiting,
    room: Arc<Room>,
    /// What the daemon knows of the open tasks' requests.
    requests: Arc<OpenRequests>,
    /// How long an answer stands that no event moved.
    stands: Duration,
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
        let requests = Arc::new(OpenRequests::of(Arc::clone(&room)));
        Case {
            folder,
            task,
            config: Config::load(&Build::compiled()).expect("the build's tables"),
            github,
            waiting: Waiting::of(&["ada"], Arc::clone(&room), Arc::clone(&requests)),
            room,
            requests,
            stands: Duration::ZERO,
        }
    }

    fn tries(&self) -> Result<(), NeedsError> {
        self.waiting.look(Outside {
            store: self.folder.store().reading(),
            config: &self.config,
            github: &self.github,
            checks: &|prs| self.github.checks(prs),
            follows: &|_, age| age < self.stands,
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
        let needs = self
            .waiting
            .needs(self.folder.store().reading(), &self.config)?;
        Ok(needs.merge.into_iter().map(|item| item.url).collect())
    }

    fn hears(&self, kind: Kind, going: bool) {
        self.waiting.hear(&GitHubEvent {
            going,
            kind,
            ..GitHubEvent::merged(&pull(APPROVED), &commit_id("aa"))
        });
    }

    fn writes(&self, key: &str, body: Body, text: Option<&str>) {
        let member = session(&format!("local_{key}"));
        self.folder
            .append(&self.task, &member, body, text)
            .expect("an entry");
    }

    /// The member `key` approves the request as `role`, with `checks`.
    fn approves(&self, key: &str, role: &str, checks: Vec<String>) {
        let verdict = Verdict {
            subject: subject(APPROVED).into(),
            required: [vec!["developer".to_owned()]].into(),
            checks,
            ..verdict_of(role, Decision::Approve)
        };
        self.writes(key, verdict.into(), Some("verdict"));
    }

    /// Everybody it needs approves the request.
    fn approved(&self) {
        for (key, role) in [
            ("developer", "developer"),
            ("peer", "developer"),
            ("security-auditor", "security-auditor"),
            ("team-lead", "team-lead"),
        ] {
            self.approves(key, role, Vec::new());
        }
    }

    /// The request stands open, unmoved and with every check ended.
    fn quiet(&mut self) {
        let link = APPROVED.to_owned();
        let ended = ci_at("aa", Some(RollupState::Success), "menu", "main");
        self.github.ci.insert(link.clone(), ended);
        let state = told(MergeStatus::Clean);
        self.github.merge_state.insert(link.clone(), state);
        self.github.states.insert(link.clone(), PrState::Open);
        let activity = Activity {
            pushed: None,
            notes: Vec::new(),
            opener: app(),
        };
        self.github.activities.insert(link, activity);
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
        base: "main".to_owned(),
        default_branch: "main".to_owned(),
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

/// Breaks: ask each five minutes though each change comes as an event; never ask again; keep a merge state that a check
/// under way may move, or whose checks GitHub did not tell; keep that GitHub had no word on it;
/// or read the checks while what was told is young.
#[test]
fn an_unmoved_request_is_read_again_after_an_hour_where_events_come() {
    let ended = ci_at("aa", Some(RollupState::Success), "menu", "main");
    let runs = ci_at("aa", Some(RollupState::Pending), "menu", "main");
    let (both, checks, merges) = ([0, 1, 1], [1, 0, 0], [1, 1, 0]);
    for (what, stands, ci, told_of, asks) in [
        (
            "events come",
            STANDS,
            Some(&ended),
            true,
            [both, checks, checks, checks, both],
        ),
        ("no event", Duration::ZERO, Some(&ended), true, [both; 5]),
        (
            "one runs",
            STANDS,
            Some(&runs),
            true,
            [both, merges, merges, merges, [1, 1, 1]],
        ),
        (
            "no checks told",
            STANDS,
            None,
            true,
            [both, merges, merges, merges, [1, 1, 1]],
        ),
        ("no word", STANDS, Some(&ended), false, [both; 5]),
    ] {
        let mut case = Case::new();
        case.stands = stands;
        if told_of {
            case.quiet();
        }
        match ci {
            Some(ci) => drop(case.github.ci.insert(APPROVED.to_owned(), ci.clone())),
            None => drop(case.github.failing.insert(Batch::Checks)),
        }
        let asked = [0, 6, 6, 47, 7].map(|minutes| {
            case.passes(minutes * 60);
            let calls = case.look();
            ["checks", "merge_states", "activity"]
                .map(|read| calls.get(read).copied().unwrap_or(0))
        });
        assert_eq!(asked, asks, "{what}");
    }

    let mut case = Case::new();
    case.quiet();
    case.stands = STANDS;
    case.look();
    case.passes(60);
    assert_eq!(case.look(), BTreeMap::new());
}

/// Break: keep for an hour what GitHub answered right after an event, which may be older than it: of the request that the
/// event names, or the merge state where it names another.
#[test]
fn an_answer_right_after_its_event_is_read_again_after_five_minutes() {
    let mut case = Case::new();
    case.quiet();
    case.stands = STANDS;
    let reads = |case: &Case, minutes: i64| {
        case.passes(minutes * 60);
        let calls = case.look();
        ["merge_states", "activity"].map(|read| calls.contains_key(read))
    };
    case.look();
    let mut elsewhere = GitHubEvent::merged(&pull(pr!(41)), &commit_id("aa"));
    elsewhere.kind = Kind::CheckSuite;
    case.waiting.hear(&elsewhere);
    let asked = [1, 6, 6, 40].map(|minutes| reads(&case, minutes));
    let state = [true, false];
    assert_eq!(asked, [state, state, [false; 2], [false; 2]]);

    case.hears(Kind::PullRequestReview, false);
    let asked = [1, 6, 6, 40].map(|minutes| reads(&case, minutes));
    assert_eq!(asked, [[true; 2], [true; 2], [false; 2], [false; 2]]);

    // Of one that is not ours the merge state alone is read.
    let mut case = Case::new();
    case.quiet();
    case.stands = STANDS;
    let ours = |(_, flag): &(SearchKind, String)| flag.starts_with("--author");
    case.github.found.retain(|search, _| !ours(search));
    assert_eq!(reads(&case, 0), state);
    case.waiting.hear(&elsewhere);
    let asked = [1, 6, 6, 40].map(|minutes| reads(&case, minutes));
    assert_eq!(asked, [state, state, [false; 2], [false; 2]]);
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
            .needs(case.folder.store().reading(), &case.config)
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
        let needs = case
            .waiting
            .needs(case.folder.store().reading(), &case.config);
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
    case.writes("developer", linked(APPROVED), None);
    case.look();
    let unread = || {
        let board = case
            .waiting
            .needs(case.folder.store().reading(), &case.config);
        board.expect("the board").unread
    };
    assert_eq!(unread(), [].into());

    case.approved();
    assert_eq!(unread(), [pull(APPROVED)].into());
    case.look();
    assert_eq!(unread(), [].into());

    case.approves(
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

/// Breaks, each in turn: list a merge that the auditor may still leave to the company, as after a push; or leave it out for
/// good once the auditor approved without the word.
#[test]
fn a_merge_is_the_owners_once_the_auditor_does_not_let_it_go() {
    let to_merge = |checks: Option<&[&str]>| {
        let mut case = Case::new();
        let files = vec![".github/dependabot.yml".to_owned()];
        case.github.files.insert(APPROVED.to_owned(), files);
        case.writes("developer", linked(APPROVED), None);
        for (key, role) in [
            ("developer", "developer"),
            ("peer", "developer"),
            ("team-lead", "team-lead"),
        ] {
            case.approves(key, role, Vec::new());
        }
        if let Some(checks) = checks {
            let checks = checks.iter().map(|&check| check.to_owned()).collect();
            case.approves("security-auditor", "security-auditor", checks);
        }
        case.look();
        case.to_merge().expect("the board")
    };
    assert_eq!(to_merge(None), [""; 0]);
    assert_eq!(to_merge(Some(&["not-critical"])), [""; 0]);
    assert_eq!(to_merge(Some(&[])), [APPROVED]);
}

/// Breaks: have GitHub list the files of a head again that the standings hold; ask each five minutes whether a request is
/// open though each change comes as an event; or keep who merges it once the table says otherwise, which no event tells.
#[test]
fn who_merges_is_worked_out_again_from_the_files_the_standings_hold() {
    let mut case = Case::new();
    case.quiet();
    case.github
        .files
        .insert(APPROVED.to_owned(), vec!["menu.md".to_owned()]);
    case.stands = STANDS;
    case.writes("developer", linked(APPROVED), None);
    case.approved();
    case.passes(30 * 60);
    let asked = |case: &Case| {
        let calls = case.look();
        ["pr_states", "pr_files"].map(|read| calls.contains_key(read))
    };
    assert_eq!(asked(&case), [true, true]);

    let known = TempDir::new().expect("a folder");
    let mut other = Case::new();
    other.quiet();
    other.github.files.clone_from(&case.github.files);
    let github = Arc::new(other.github);
    let reading = Arc::clone(&github);
    let looks = RequestSources {
        store: Arc::clone(case.folder.shared().reading()),
        settings: configured(case.config.clone(), StaffLimits::default()),
        github: Arc::clone(&github) as _,
        carry: Arc::new(KeptCarry::new(
            github,
            Known::new(known.path()),
            Carry::monotonic(),
        )),
        checks: Box::new(move |prs| reading.checks(prs)),
    };
    let stand = |case: &Case| {
        let files = KeptFiles::default();
        case.requests.look(&looks, &files).expect("a look");
        let told = case.requests.told();
        assert!(
            told.of(&pull(APPROVED)).is_some(),
            "it is one of an open task"
        );
        case.requests.list(&looks, &files, case.requests.changes());
    };
    case.room.open(mailroom(known.path()));
    case.passes(6 * 60);
    stand(&case);
    assert_eq!(asked(&case), [false, false]);
    assert_eq!(case.to_merge().expect("the board"), Vec::<String>::new());

    case.config.approvals.merge = toml::from_str(OWNED).expect("a table");
    case.passes(6 * 60);
    stand(&case);
    assert_eq!(asked(&case), [false, false]);
    assert_eq!(case.to_merge().expect("the board"), [APPROVED]);
}
