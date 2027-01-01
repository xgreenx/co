//! The App's approvals of other people's pull requests: when one is given, when it is taken back, and who hears of what
//! GitHub refuses.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    mem,
    sync::{
        Arc,
        Mutex,
        mpsc,
    },
    thread,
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
    Size,
};
use co_messages::{
    members::KeptStaff,
    messages::record::{
        PrHold,
        PrUnhold,
        Record,
    },
};
use co_watch::{
    appapprovals::{
        AppApprovals,
        ApprovalNews,
        Kept,
        Looked,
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
pub(crate) struct Site {
    pub(crate) asked: Arc<Mutex<Vec<String>>>,
    /// The status that GitHub refuses with.
    refuses: Arc<Mutex<Option<u16>>>,
    /// The commits of the approvals that a dead run left, by the link of the request; none where GitHub gives no answer.
    left: Arc<Mutex<BTreeMap<String, Option<Vec<Sha>>>>>,
}

impl Site {
    /// A GitHub where a dead run left the approvals of the commits in `left`.
    pub(crate) fn leaving(left: BTreeMap<String, Option<Vec<Sha>>>) -> Site {
        Site {
            left: Arc::new(Mutex::new(left)),
            ..Site::default()
        }
    }

    fn asks(&self, what: String) -> Result<(), ActError> {
        self.asked.lock().whole().push(what);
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
    fn before(&self, act: &Act, _: &Doer, _: bool) -> Result<Before, ActError> {
        panic!("{act:?} was begun")
    }

    fn start(&self, act: &Act, _: &Doer, _: &Before) -> Seen {
        panic!("{act:?} was started")
    }

    fn seen(&self, act: &Act, _: &Before, _: Option<&str>) -> Seen {
        panic!("{act:?} was read")
    }

    fn waits(&self, _: &Act, _: &Before) -> Option<HeldBack> {
        None
    }

    fn approve(&self, pr: &PullRequestRef, head: &Sha) -> Result<(), ActError> {
        self.asks(format!("give {pr} {head}"))
    }

    fn retract(
        &self,
        pr: &PullRequestRef,
        head: &Sha,
        approvals: &BTreeSet<u64>,
    ) -> Result<bool, ActError> {
        self.asks(format!("take back {approvals:?} {pr} {head}"))
            .map(|()| true)
    }

    fn take_back_left(&self, pr: &PullRequestRef) -> Result<Vec<Sha>, ActError> {
        let link = pr.to_string();
        self.asked.lock().whole().push(link.clone());
        match self.left.lock().whole().get_mut(&link) {
            None => Ok(Vec::new()),
            Some(None) => Err(ActError::Stands("no answer".to_owned())),
            Some(Some(commits)) => Ok(mem::take(commits)),
        }
    }
}

/// A desk whose task links PR 9, and the duty over it.
struct Approving {
    desk: Desk,
    site: Site,
    round: Round,
    duty: AppApprovals<FakeGitHub, Site, Round>,
    kept: Kept,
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
            kept: Kept::default(),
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
            draft: None,
        });
    }

    fn rounds(&self, approval: Approval) {
        *self.round.0.lock().whole() = approval;
        self.event();
    }

    /// The daemon starts anew: of the duty what it keeps is left alone, as its file holds it.
    fn restart(&mut self) {
        let kept = serde_json::to_string(&self.kept).expect("what it keeps");
        self.kept = serde_json::from_str(&kept).expect("the same again");
        self.duty.looked = Looked::default();
    }

    /// What a pass `after` [`NOW`] asks of GitHub, and whom it tells what.
    fn pass(&mut self, after: Duration) -> (Vec<String>, Vec<(String, String)>) {
        let now: Timestamp = NOW.parse().expect("a time");
        let tells = self.duty.pass(&mut self.kept, now + after).expect("a pass");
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
        title: "Keys that turn".to_owned(),
        ready_since: "2026-12-17T08:00:00+00:00".parse().unwrap(),
        size: Size {
            files: 3,
            added: 10,
            removed: 2,
        },
        state: PrState::Open,
        draft,
        fork: false,
        author: Login::from(opener),
        member: false,
        base: "main".into(),
        branch: "feature".to_owned(),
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
    format!("take back {{1}} {URL} {HEAD}")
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

/// Breaks: leave the approval while somebody asks for changes or holds the request, and its author merges on it; take what
/// the duty took back for a person's dismissal, and none is given again where no review is newer; or keep that in the
/// daemon's memory alone.
#[test]
fn an_approval_taken_back_is_given_again_once_it_is_due() {
    for since in [REVIEWED, ANEW] {
        let mut approving = Approving::new();
        approving.reviewed(vec![review(BOT_LOGIN, ReviewState::Approved)]);
        approving.rounds(Approval::Undue { head: head() });
        assert_eq!(approving.asks(), [taken_back()]);
        approving.reviewed(vec![review(BOT_LOGIN, ReviewState::Dismissed)]);
        approving.restart();
        assert_eq!(approving.asks(), [""; 0], "none stands");
        approving.rounds(due(since));
        assert_eq!(approving.asks(), [given()], "{since}");
    }
}

/// Break: count an approval that GitHub kept as taken back, and a person who dismisses it later is overruled.
#[test]
fn an_approval_that_github_kept_is_a_person_s_to_dismiss() {
    let mut approving = Approving::new();
    approving.reviewed(vec![review(BOT_LOGIN, ReviewState::Approved)]);
    approving.rounds(Approval::Undue { head: head() });
    *approving.site.refuses.lock().whole() = Some(403);
    let (asked, told) = approving.pass(Duration::ZERO);
    assert_eq!((asked, told.len()), (vec![taken_back()], 1));
    *approving.site.refuses.lock().whole() = None;
    approving.rounds(due(REVIEWED));
    assert_eq!(approving.asks(), [""; 0], "it stands");
    approving.reviewed(vec![review(BOT_LOGIN, ReviewState::Dismissed)]);
    assert_eq!(approving.asks(), [""; 0], "a person dismissed it");
    approving.rounds(due(ANEW));
    assert_eq!(approving.asks(), [given()]);
}

/// Breaks: take back the approval of the newest commit alone, and one of an earlier commit counts on where no push
/// dismisses it; or take back a person's.
#[test]
fn every_standing_approval_of_the_application_is_taken_back() {
    let mut approving = Approving::new();
    let numbered = |id: u64, author: &str, commit: Sha| GitHubReview {
        id,
        commit: Some(commit),
        ..review(author, ReviewState::Approved)
    };
    let earlier = commit_id("01d");
    approving.reviewed(vec![
        numbered(1, BOT_LOGIN, earlier),
        numbered(2, "bo", head()),
        numbered(3, BOT_LOGIN, head()),
        GitHubReview {
            id: 4,
            ..review(BOT_LOGIN, ReviewState::Dismissed)
        },
    ]);
    approving.rounds(Approval::Undue { head: head() });
    let both = format!("take back {{1, 3}} {URL} {HEAD}");
    assert_eq!(approving.asks(), [both]);
}

/// Breaks: let the duty sleep through a hold, or look at no held request before the time of the look at all of them, and its
/// author merges meanwhile.
#[test]
fn a_hold_and_its_end_bring_a_look_at_once() {
    let mut approving = Approving::new();
    approving.reviewed(vec![review(BOT_LOGIN, ReviewState::Approved)]);
    assert_eq!(approving.asks(), [""; 0]);
    let mut news = approving
        .duty
        .news()
        .expect("the news")
        .expect("it has some");
    let (wakes, woken) = mpsc::channel();
    thread::spawn(move || while news.wait().is_ok() && wakes.send(()).is_ok() {});
    let wakes = || {
        let woke = woken.recv_timeout(Duration::from_secs(20));
        woke.expect("the duty wakes");
    };
    wakes();
    let mut held = |approval: Approval, line: Record| {
        *approving.round.0.lock().whole() = approval;
        approving.desk.room.add(vec![line]).expect("a line");
        wakes();
        approving.asks()
    };
    let hold = Record::PrHeld(PrHold {
        pr: pull(URL),
        by: LEAD.to_owned(),
        at: NOW.parse().expect("a time"),
        reason: "it drops the old column".to_owned(),
        finder: None,
    });
    assert_eq!(held(Approval::Undue { head: head() }, hold), [taken_back()]);
    let end = Record::PrUnheld(PrUnhold {
        pr: pull(URL),
        holder: LEAD.to_owned(),
        finder: None,
        yes: None,
        by: LEAD.to_owned(),
        at: NOW.parse().expect("a time"),
    });
    assert_eq!(held(Approval::Undue { head: head() }, end), [taken_back()]);
}

/// Breaks: try again what GitHub refused; tell it at each pass; tell nobody; try no other failure again; or let one refusal
/// silence the other act at that commit.
#[test]
fn a_refusal_is_told_once_and_only_another_failure_is_tried_again() {
    let mut approving = Approving::new();
    approving.reviewed(vec![review(BOT_LOGIN, ReviewState::Approved)]);
    approving.rounds(Approval::Undue { head: head() });
    *approving.site.refuses.lock().whole() = Some(502);
    let (asked, told) = approving.pass(Duration::ZERO);
    assert_eq!((asked, told), (vec![taken_back()], Vec::new()));
    let tried = approving.duty.tried().iter();
    let failed = tried.map(|one| (one.key.to_string(), one.failed.is_some()));
    let key = format!("approval {}", pull(URL));
    assert_eq!(failed.collect::<Vec<_>>(), [(key, true)]);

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
    approving.restart();
    assert_eq!(approving.asks(), [""; 0], "the same commit");

    approving.reviewed(Vec::new());
    approving.rounds(due(ANEW));
    let (asked, told) = approving.pass(Duration::ZERO);
    assert_eq!((asked, told.len()), (vec![given()], 1));
    approving.restart();
    assert_eq!(approving.asks(), [""; 0], "refused as well");
}
