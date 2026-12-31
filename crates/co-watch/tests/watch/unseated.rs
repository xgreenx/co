//! Requests that wait for a review nobody was called for: when their lead hears of one, and what ends that.

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Decision,
    Presence,
    PullRequestRef,
    Refusal,
    StaffLimits,
};
use co_fixtures::{
    github::FakeGitHub,
    movers::none_carried,
    settings::{
        configured,
        settings,
    },
    tasks::{
        HEAD,
        URL,
        commit_id,
        pull,
    },
};
use co_messages::{
    envelope::SentTo,
    msg::runs::Sitting as _,
};
use co_store::{
    action::Action,
    roster::{
        Began,
        Change,
        Holds,
    },
};
use co_watch::{
    duty::{
        Duty as _,
        Passed,
    },
    unseated::{
        LacksReviews,
        Missing,
        ReviewsJudged,
        TellsLacks,
        Unseated,
        UnseatedTold,
    },
};
use jiff::Timestamp;

use crate::calls::{
    AUTHOR,
    DRAFT,
    FIRST,
    LEAD,
    NEXT,
    READY,
    Seats,
    Told,
    judge,
};

const AUDITOR: &str = "local_auditor";

/// How the merge judge judged the reviews of the request; none where it never did.
#[derive(Clone, Default)]
pub(crate) struct Judged(Arc<Mutex<Option<ReviewsJudged>>>);

impl Judged {
    /// It lacks `missing` at `sha` from now on.
    fn misses(&self, sha: &str, missing: Missing) {
        let head = Some(commit_id(sha));
        let lacks = LacksReviews {
            head,
            missing,
            answers: 0,
        };
        *self.0.lock().unwrap() = Some(ReviewsJudged::Lacks(lacks));
    }

    /// It lacks the approve of `roles` at `sha` from now on.
    fn lacks(&self, sha: &str, roles: &[&str]) {
        let groups = roles.iter().map(|&role| vec![role.to_owned()]).collect();
        self.misses(sha, Missing::Of(groups));
    }

    /// Its judgement is old from now on.
    fn is_old(&self) {
        *self.0.lock().unwrap() = Some(ReviewsJudged::Old);
    }
}

impl TellsLacks for Judged {
    fn lacks(&self) -> BTreeMap<PullRequestRef, ReviewsJudged> {
        let judged = self.0.lock().unwrap().clone();
        judged.map(|lacks| (pull(URL), lacks)).into_iter().collect()
    }
}

impl Seats {
    fn unseated(&self, judged: &Judged) -> Unseated {
        Unseated {
            staff: Arc::clone(&self.duty.staff),
            sends: self.desk.duties.sends.clone(),
            settings: settings(StaffLimits::default()),
            board: self.duty.board.clone(),
            lacks: Arc::new(judged.clone()),
            carried: none_carried(),
            next: None,
        }
    }

    /// What one pass at `at` told, each to whom.
    fn told_of(&self, judged: &Judged, at: &str) -> Vec<(String, String)> {
        self.desk.at(&format!("2026-12-17T{at}Z"));
        let passed = self.desk.duties.turn(&mut self.unseated(judged));
        let Passed::Told(ids) = passed else {
            panic!("the pass did not run: {passed:?}")
        };
        let sent = ids.into_iter().map(|id| self.desk.room.logged(id));
        sent.map(|sent| (sent.to.join(" "), sent.text)).collect()
    }
}

/// The board as a daemon left it that passed over each request linked before the calls of reviewers began: the request is
/// on it neither with a seat nor with a reason.
fn passed_over() -> Seats {
    let seats = Seats::of(READY);
    seats.duty.board.show(BTreeMap::new(), BTreeMap::new());
    seats
}

/// Breaks, each in turn: tell at once; tell again at each pass; leave out the role; go by the seats alone, and a request
/// that is on no list stays unseen; or let the ask stand once a seat is open.
#[test]
fn a_request_that_nobody_was_called_for_is_told_once_until_its_seat_opens() {
    let mut seats = passed_over();
    let judged = Judged::default();
    judged.lacks(HEAD, &["developer"]);
    assert_eq!(seats.told_of(&judged, "10:05:00"), []);
    assert_eq!(seats.told_of(&judged, "10:24:59"), []);
    let told = seats.told_of(&judged, "10:25:00");
    let [(to, text)] = told.as_slice() else {
        panic!("{told:?}")
    };
    assert_eq!(to, LEAD);
    let says = format!("{URL} lacks a review as developer, at `");
    assert!(text.starts_with(&says), "{text}");
    assert_eq!(seats.told_of(&judged, "11:25:00"), []);
    assert_eq!(seats.open(LEAD), 1);

    seats.turn();
    let before = seats.open(LEAD);
    assert_eq!(seats.told_of(&judged, "11:26:00"), []);
    assert_eq!(seats.open(LEAD), before - 1, "the seat ends the ask");
}

/// The role approved already. Break: say that it lacks a review, and its lead finds that approve in the thread.
#[test]
fn answers_that_wait_for_their_judgement_are_told_as_such() {
    let seats = passed_over();
    let judged = Judged::default();
    let lacks = LacksReviews {
        head: Some(commit_id(HEAD)),
        missing: Missing::Of(vec![vec!["developer".to_owned()]]),
        answers: 2,
    };
    *judged.0.lock().unwrap() = Some(ReviewsJudged::Lacks(lacks));
    assert_eq!(seats.told_of(&judged, "10:05:00"), []);
    let told = seats.told_of(&judged, "10:25:00");
    let text = &told[0].1;
    let says = "has 2 answer(s) of its author that wait for the judgement of developer";
    assert!(
        text.contains(says) && !text.contains("lacks a review"),
        "{text}"
    );
    assert!(text.contains(&format!("{URL}#developer")), "{text}");
}

/// The developer has the seat, and the count holds the answers that wait for them too. Break: name it as that of the others.
#[test]
fn answers_of_a_role_that_has_its_seat_are_not_counted_for_another() {
    let mut seats = passed_over();
    seats.turn();
    let judged = Judged::default();
    let of = |role: &str| vec![role.to_owned()];
    let lacks = LacksReviews {
        head: Some(commit_id(HEAD)),
        missing: Missing::Of(vec![of("developer"), of("architect")]),
        answers: 3,
    };
    *judged.0.lock().unwrap() = Some(ReviewsJudged::Lacks(lacks));
    assert_eq!(seats.told_of(&judged, "10:05:00"), []);
    let told = seats.told_of(&judged, "10:25:00");
    let text = &told[0].1;
    let says = "has answers of its author that wait for the judgement of architect";
    assert!(text.contains(says), "{text}");
}

/// Break: go by the merge judge alone, which a rehearsal does not run.
#[test]
fn a_request_that_was_never_judged_goes_by_its_thread() {
    let seats = passed_over();
    seats.verdict(AUTHOR, "developer", Decision::Approve);
    seats.verdict(LEAD, "team-lead", Decision::Approve);
    let judged = Judged::default();
    assert_eq!(seats.told_of(&judged, "10:05:00"), []);
    let told = seats.told_of(&judged, "10:25:00");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].1.contains("lacks a review as developer"),
        "{told:?}"
    );
}

/// Breaks, each in turn: count from the first commit; forget what is known while the judgement is old; or tell of a request
/// whose seats the daemon has yet to read.
#[test]
fn a_new_commit_starts_the_time_anew_and_an_old_judgement_does_not() {
    let seats = Seats::of(READY);
    let judged = Judged::default();
    judged.lacks(HEAD, &["developer"]);
    for at in ["09:00:00", "09:30:00"] {
        assert_eq!(seats.told_of(&judged, at), [], "the board is not filled");
    }
    seats.duty.board.show(BTreeMap::new(), BTreeMap::new());
    assert_eq!(seats.told_of(&judged, "10:05:00"), []);
    judged.lacks(NEXT, &["developer"]);
    assert_eq!(seats.told_of(&judged, "10:20:00"), []);
    judged.is_old();
    assert_eq!(seats.told_of(&judged, "10:30:00"), []);
    judged.lacks(NEXT, &["developer"]);
    assert_eq!(seats.told_of(&judged, "10:39:59"), []);
    assert_eq!(seats.told_of(&judged, "10:40:00").len(), 1);
    assert_eq!(seats.open(LEAD), 1);
    judged.lacks(HEAD, &["developer"]);
    assert_eq!(seats.told_of(&judged, "10:41:00"), []);
    assert_eq!(seats.open(LEAD), 0, "the ask was of another commit");
}

/// Breaks, each in turn: tell of a request whose seat is open or read; of one that a reason keeps closed; or pass over a
/// role without a seat beside one that has it.
#[test]
fn a_seat_or_a_reason_leaves_nothing_to_tell() {
    let quiet = |seats: &Seats, roles: &[&str]| {
        let judged = Judged::default();
        judged.lacks(HEAD, roles);
        seats.told_of(&judged, "10:05:00");
        seats.told_of(&judged, "10:25:00").is_empty()
    };
    let mut open = Seats::of(READY);
    open.turn();
    assert!(quiet(&open, &["developer", "team-lead"]));
    open.take(FIRST, Some(URL)).unwrap();
    assert!(quiet(&open, &["developer"]));
    assert!(!quiet(&open, &["developer", "architect"]));

    let mut draft = Seats::of(DRAFT);
    draft.turn();
    assert!(quiet(&draft, &["developer"]));

    let mut reviewed = Seats::of(Told { ..READY });
    for (by, role) in [(FIRST, "developer"), (LEAD, "team-lead")] {
        reviewed.verdict(by, role, Decision::Approve);
    }
    reviewed.turn();
    assert!(!quiet(&reviewed, &["architect"]), "the two judges disagree");
}

impl Seats {
    /// Asks for the verdict at `review`, where the mailroom knows who works on what.
    fn call(&self, review: &str) -> Result<SentTo, Refusal> {
        let free = self.takes().open();
        let set = self.duty.settings.now();
        let runners = self.duty.staff.runs(free.as_deref(), &set).unwrap();
        self.desk.knows(runners);
        self.sends(review, "Please review it.", judge())
    }

    /// Whether a seat of the request is open to `role`.
    fn open_to(&self, role: &str) -> bool {
        let followed = self.duty.board.seats(&pull(URL)).unwrap();
        let mut roles = followed.seats.into_iter().flat_map(|seat| seat.group);
        roles.any(|one| one == role)
    }
}

/// Breaks: take the author's own approve for the verdict of its role, and the lead's ask waits where no seat opens; or open a
/// second seat for who judged this very commit.
#[test]
fn the_leads_call_opens_the_seat_of_the_authors_own_role() {
    let mut seats = Seats::of(READY);
    let mut config = seats.duty.settings.now().config.clone();
    config.routing.always = vec![vec!["team-lead".to_owned()]];
    seats.duty.settings = configured(config, StaffLimits::default());
    seats.verdict(AUTHOR, "developer", Decision::Approve);
    seats.turn();
    assert!(!seats.open_to("developer"), "no rule asks for one");
    let judged = Judged::default();
    judged.lacks(HEAD, &["developer"]);
    for at in ["10:05:00", "10:25:00"] {
        seats.told_of(&judged, at);
    }
    seats.call(&format!("{URL}#developer")).unwrap();
    seats.turn();
    assert!(seats.open_to("developer"));

    seats.verdict(FIRST, "developer", Decision::Approve);
    seats.turn();
    assert!(!seats.open_to("developer"), "it judged this commit");
}

/// A request that nobody was called for, with a verdict of the role that it lacks at an older commit. Breaks, each in turn:
/// refuse the call that the lead is told of; open no seat for it; close the seat again once the lead's ask is over; or let
/// one that lacks nothing be called for.
#[test]
fn the_leads_call_opens_the_seat_that_nobody_was_called_for() {
    let mut seats = Seats::of(READY);
    seats.desk.hire(AUDITOR, "dry-auditor", "security-auditor");
    seats.is(AUDITOR, "security-auditor", Presence::Idle);
    seats.verdict(AUDITOR, "security-auditor", Decision::Approve);
    // The auditor's chat went on from the review to other work.
    let at = "2026-12-17T10:01:00Z".parse::<Timestamp>().unwrap().into();
    let review = Action::review("security-auditor", pull(URL).into());
    for (conversation, actions) in [("c-1", vec![review]), ("c-2", Vec::new())] {
        let began = Began {
            at,
            session: AUDITOR.to_owned(),
            conversation: conversation.to_owned(),
            empty: true,
        };
        seats.desk.roster(Change::Began(began), "began");
        let holds = Holds {
            at,
            session: AUDITOR.to_owned(),
            conversation: conversation.to_owned(),
            actions,
            begun: true,
            given: Vec::new(),
        };
        seats.desk.roster(Change::Holds(holds), "holds");
    }
    seats.github(Told { sha: NEXT, ..READY });
    seats.turn();
    let role = format!("{URL}#security-auditor");
    let refused = seats
        .call(&role)
        .expect_err("nobody was asked to call for it");
    assert!(refused.to_string().contains("nobody reads"), "{refused}");

    let judged = Judged::default();
    judged.lacks(NEXT, &["security-auditor"]);
    assert_eq!(seats.told_of(&judged, "10:05:00"), []);
    let told = seats.told_of(&judged, "10:25:00");
    assert!(
        told[0].1.contains(&format!(
            "`co msg send {role} --verdict {URL} --body-file -`"
        )),
        "{told:?}"
    );
    seats.call(&role).unwrap();
    for at in ["10:26:00", "10:50:00"] {
        seats.turn();
        assert!(seats.open_to("security-auditor"));
        assert_eq!(seats.told_of(&judged, at), []);
    }
    seats.take(AUDITOR, Some(URL)).unwrap();
}

/// Breaks, each in turn: take a review whose role nothing names for none; tell of it beside an open seat; or name the lead's
/// own role as one to call.
#[test]
fn a_review_of_no_named_role_is_a_developers_and_a_lead_needs_no_seat() {
    let seats = passed_over();
    let judged = Judged::default();
    judged.misses(HEAD, Missing::Any);
    assert_eq!(seats.told_of(&judged, "10:05:00"), []);
    let told = seats.told_of(&judged, "10:25:00");
    assert!(told[0].1.contains(&format!("{URL}#developer")), "{told:?}");

    let mut open = Seats::of(READY);
    open.turn();
    assert_eq!(open.told_of(&judged, "10:05:00"), []);
    assert_eq!(open.told_of(&judged, "10:25:00"), []);

    let of_lead = passed_over();
    judged.lacks(HEAD, &["team-lead"]);
    of_lead.told_of(&judged, "10:05:00");
    let told = of_lead.told_of(&judged, "10:25:00");
    assert!(
        told[0].1.contains("`co verdict`") && !told[0].1.contains("co msg send"),
        "{told:?}"
    );
}

/// Breaks: leave out that GitHub did not tell how a request stands, and it reads as one that has all its seats; or count one
/// that it told of.
#[test]
fn a_request_that_github_tells_nothing_of_is_counted_as_unread() {
    let counts = |seats: &Seats| {
        let mut told = UnseatedTold::default();
        let mut duty = seats.unseated(&Judged::default());
        duty.pass(&mut told, "2026-12-17T10:05:00Z".parse().unwrap())
            .unwrap();
        (told.looked(), told.unread())
    };
    let mut told = Seats::of(READY);
    told.turn();
    assert_eq!(counts(&told), (Some(1), 0));

    let mut silent = Seats::of(READY);
    silent.reads(Arc::new(FakeGitHub::new()));
    silent.turn();
    assert_eq!(counts(&silent), (Some(1), 1));
}
