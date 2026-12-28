//! The App's approvals of other people's pull requests: when one is given, when it is taken back, and who hears of what
//! GitHub refuses.

use std::{
    collections::BTreeMap,
    mem,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    At,
    Doer,
    PrState,
    PullRequestRef,
    Refusal,
    Sha,
    StaffLimits,
    Whole as _,
};
use co_fixtures::{
    github::{
        APP_LOGIN,
        BOT_LOGIN,
        FakeGitHub,
    },
    settings::settings,
    tasks::{
        HEAD,
        URL,
        commit_id,
        pull,
    },
};
use co_github::{
    Act,
    ActError,
    Acting,
    Approval,
    Association,
    Before,
    GitHubError,
    GitHubReview,
    Head,
    HeldBack,
    Login,
    ReviewState,
    Seen,
};
use co_messages::members::KeptStaff;
use co_watch::{
    appapprovals::{
        AppApprovals,
        ApprovalNews,
        Looked,
        Refused,
        Rounds,
    },
    duty::Duty as _,
    event::GitHubEvent,
    hook::Kind,
    prs::Hears as _,
};
use jiff::Timestamp;

use crate::duties::Desk;

const NOW: &str = "2026-12-17T10:05:00+00:00";
/// When the newest review approved, and when a newer one did.
const REVIEWED: &str = "2026-12-17T10:00:00+00:00";
const ANEW: &str = "2026-12-17T10:04:00+00:00";
/// Between the two.
const BETWEEN: &str = "2026-12-17T10:02:00+00:00";
const LEAD: &str = "local_team-lead";

/// How far the reviews of PR 9 are, as the test says it.
#[derive(Clone)]
struct Round(Arc<Mutex<Approval>>);

impl Rounds for Round {
    fn approval(&self, _: &PullRequestRef) -> Result<Approval, Refusal> {
        Ok(self.0.lock().whole().clone())
    }
}

/// What the duty asked of GitHub, and how GitHub answers.
#[derive(Clone, Default)]
struct Site {
    asked: Arc<Mutex<Vec<String>>>,
    /// The status that GitHub refuses with.
    refuses: Arc<Mutex<Option<u16>>>,
}

impl Site {
    fn asks(&self, what: &str, act: &Act) -> Result<(), ActError> {
        let Act::Approve { pr, head } = act else {
            panic!("{act:?}");
        };
        self.asked
            .lock()
            .whole()
            .push(format!("{what} {pr} {head}"));
        match *self.refuses.lock().whole() {
            None => Ok(()),
            Some(status) => Err(ActError::GitHub(GitHubError::Failed {
                command: "gh api".to_owned(),
                stderr: format!("gh: no (HTTP {status})"),
            })),
        }
    }
}

impl Acting for Site {
    fn before(&self, act: &Act, doer: &Doer, pressed: bool) -> Result<Before, ActError> {
        assert_eq!((doer.to_string().as_str(), pressed), ("app", false));
        self.asks("give", act)?;
        Ok(Before {
            at: NOW.parse().expect("a time"),
            by: None,
            program: false,
            newest: None,
            approvals: Vec::new(),
            base: None,
            draft: false,
            pressed,
        })
    }

    fn start(&self, _: &Act, _: &Doer, _: &Before) -> Seen {
        Seen::Done {
            link: None,
            by: None,
        }
    }

    fn seen(&self, act: &Act, _: &Before, _: Option<&str>) -> Seen {
        panic!("{act:?} was read")
    }

    fn waits(&self, _: &Act, _: &Before) -> Option<HeldBack> {
        None
    }

    fn retract(&self, act: &Act) -> Result<bool, ActError> {
        self.asks("take back", act).map(|()| true)
    }
}

/// A desk whose task links PR 9, and the duty over it.
struct Approving {
    desk: Desk,
    site: Site,
    round: Round,
    duty: AppApprovals<FakeGitHub, Site, Round>,
    told: Refused,
}

impl Approving {
    /// PR 9, opened by a person and ready, whose every review approves it since [`REVIEWED`].
    fn new() -> Approving {
        let desk = Desk::planned(&[]);
        let (site, round) = (Site::default(), Round(Arc::new(Mutex::new(due(REVIEWED)))));
        let duty = AppApprovals {
            staff: Arc::new(KeptStaff::of(Arc::clone(desk.store.reading()))),
            settings: settings(StaffLimits::default()),
            github: Arc::new(shown("grace", false, Vec::new())),
            acting: site.clone(),
            rounds: round.clone(),
            news: ApprovalNews::of(Arc::clone(&desk.duties.sends.room)),
            looked: Looked::default(),
        };
        Approving {
            desk,
            site,
            round,
            duty,
            told: Refused::default(),
        }
    }

    /// GitHub shows `reviews` of PR 9 from now on, and says that it was reviewed.
    fn reviewed(&mut self, reviews: Vec<GitHubReview>) {
        self.duty.github = Arc::new(shown("grace", false, reviews));
        self.event();
    }

    fn event(&self) {
        let pr = pull(URL);
        self.duty.news.hear(&GitHubEvent {
            delivery: None,
            kind: Kind::PullRequestReview,
            repo: pr.repo,
            number: Some(pr.number),
            head: None,
            outside: None,
            going: false,
            change: None,
            branch: None,
            workflow: None,
            base: None,
        });
    }

    fn rounds(&self, approval: Approval) {
        *self.round.0.lock().whole() = approval;
        self.event();
    }

    /// What a pass `after` [`NOW`] asks of GitHub, and whom it tells what.
    fn pass(&mut self, after: Duration) -> (Vec<String>, Vec<(String, String)>) {
        let now: Timestamp = NOW.parse().expect("a time");
        let tells = self.duty.pass(&mut self.told, now + after).expect("a pass");
        let asked = mem::take(&mut *self.site.asked.lock().whole());
        let told = tells.into_iter().map(|tell| (tell.address, tell.text));
        (asked, told.collect())
    }

    /// The same at [`NOW`], where nobody is told a thing.
    fn asks(&mut self) -> Vec<String> {
        let (asked, told) = self.pass(Duration::ZERO);
        assert_eq!(told, []);
        asked
    }
}

fn head() -> Sha {
    commit_id(HEAD)
}

fn due(since: &str) -> Approval {
    Approval::Due {
        head: head(),
        since: since.parse().expect("a time"),
    }
}

/// GitHub with PR 9, which `opener` opened, and its `reviews`.
fn shown(opener: &str, draft: bool, reviews: Vec<GitHubReview>) -> FakeGitHub {
    let mut github = FakeGitHub::new();
    let head = Head {
        sha: head(),
        additions: 10,
        deletions: 2,
        files: 3,
        state: PrState::Open,
        draft,
        fork: false,
        author: Login::from(opener),
        member: false,
        base: "main".into(),
        deleted_base: None,
        asked: Vec::new(),
    };
    github.head_states = BTreeMap::from([(URL.to_owned(), head)]);
    github.posted = BTreeMap::from([(URL.to_owned(), reviews)]);
    github
}

/// A review by `author` in `state`, given at [`BETWEEN`].
fn review(author: &str, state: ReviewState) -> GitHubReview {
    GitHubReview {
        commit: Some(head()),
        body: String::new(),
        state,
        author: author.to_owned(),
        association: Association::Member,
        bot: false,
        id: 1,
        at: Some(BETWEEN.parse::<At>().expect("a time")),
    }
}

fn given() -> String {
    format!("give {URL} {HEAD}")
}

fn taken_back() -> String {
    format!("take back {URL} {HEAD}")
}

/// Breaks: give one at each pass; count a person's approval for the App's; or keep what was given in the duty alone, and a
/// daemon that starts anew gives a second one.
#[test]
fn a_reviewed_request_is_approved_once_over_a_restart_too() {
    let mut approving = Approving::new();
    approving.reviewed(vec![review("bo", ReviewState::Approved)]);
    assert_eq!(approving.asks(), [given()]);
    assert_eq!(approving.asks(), [""; 0], "nothing happened since");
    approving.reviewed(vec![review(BOT_LOGIN, ReviewState::Approved)]);
    assert_eq!(approving.asks(), [""; 0]);
    approving.duty.looked = Looked::default();
    assert_eq!(approving.asks(), [""; 0], "after a restart");
}

/// Breaks: ask GitHub for the approval of a request that the App opened itself, of a draft, or of one whose round is not
/// finished.
#[test]
fn neither_an_own_request_nor_a_draft_nor_an_unfinished_round_is_approved() {
    let mut approving = Approving::new();
    for github in [
        shown(APP_LOGIN, false, Vec::new()),
        shown("grace", true, Vec::new()),
    ] {
        approving.duty.github = Arc::new(github);
        approving.duty.looked = Looked::default();
        assert_eq!(approving.asks(), [""; 0]);
    }
    approving.duty.github = Arc::new(shown("grace", false, Vec::new()));
    approving.rounds(Approval::Open);
    approving.duty.looked = Looked::default();
    assert_eq!(approving.asks(), [""; 0]);
    approving.rounds(due(REVIEWED));
    assert_eq!(approving.asks(), [given()], "the round ended");
}

/// Breaks: give a second one at once; or give none any more, though a reviewer approved since.
#[test]
fn after_a_dismissed_approval_a_newer_review_brings_another() {
    let mut approving = Approving::new();
    approving.reviewed(vec![review(BOT_LOGIN, ReviewState::Dismissed)]);
    assert_eq!(approving.asks(), [""; 0]);
    approving.rounds(due(ANEW));
    assert_eq!(approving.asks(), [given()]);
}

/// Break: leave the approval while a reviewer asks for changes, and its author merges on it.
#[test]
fn changes_take_the_approval_back_and_the_next_approve_gives_it_again() {
    let mut approving = Approving::new();
    assert_eq!(approving.asks(), [given()]);
    approving.rounds(Approval::Undue { head: head() });
    assert_eq!(approving.asks(), [taken_back()]);
    approving.reviewed(vec![review(BOT_LOGIN, ReviewState::Dismissed)]);
    approving.rounds(due(ANEW));
    assert_eq!(approving.asks(), [given()]);
}

/// Breaks: try again what GitHub refused; tell it at each pass; tell nobody; or try no other failure again.
#[test]
fn a_refusal_is_told_once_and_only_another_failure_is_tried_again() {
    let mut approving = Approving::new();
    approving.rounds(Approval::Undue { head: head() });
    *approving.site.refuses.lock().whole() = Some(502);
    let (asked, told) = approving.pass(Duration::ZERO);
    assert_eq!((asked, told), (vec![taken_back()], Vec::new()));
    let failed = approving
        .duty
        .tried()
        .iter()
        .map(|one| one.failed.is_some());
    assert_eq!(failed.collect::<Vec<_>>(), [true]);

    *approving.site.refuses.lock().whole() = Some(403);
    let later = Duration::from_secs(5 * 60);
    assert_eq!(
        approving.duty.next(NOW.parse().expect("a time")),
        Some(NOW.parse::<Timestamp>().expect("a time") + later)
    );
    let (asked, told) = approving.pass(later);
    assert_eq!(asked, [taken_back()]);
    let [(address, text)] = &told[..] else {
        panic!("{told:?}");
    };
    assert_eq!(address, LEAD);
    assert!(
        text.contains("still stands") && text.contains("(HTTP 403)"),
        "{text}"
    );
    approving.event();
    approving.duty.looked = Looked::default();
    assert_eq!(
        approving.asks(),
        [""; 0],
        "the same commit, after a restart"
    );
    let _desk = &approving.desk;
}
