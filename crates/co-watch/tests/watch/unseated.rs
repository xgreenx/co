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
    PullRequestRef,
    StaffLimits,
};
use co_fixtures::{
    movers::none_carried,
    settings::settings,
    tasks::{
        HEAD,
        URL,
        commit_id,
        pull,
    },
};
use co_watch::{
    duty::Passed,
    unseated::{
        LacksReviews,
        TellsLacks,
        Unseated,
    },
};

use crate::calls::{
    AUTHOR,
    DRAFT,
    FIRST,
    LEAD,
    NEXT,
    READY,
    Seats,
    Told,
};

/// What the merge judge says that the request lacks; none where it never judged it.
#[derive(Clone, Default)]
pub(crate) struct Judged(Arc<Mutex<Option<Option<LacksReviews>>>>);

impl Judged {
    /// It lacks the approve of `roles` at `sha` from now on.
    fn lacks(&self, sha: &str, roles: &[&str]) {
        let groups = roles.iter().map(|&role| vec![role.to_owned()]).collect();
        let head = Some(commit_id(sha));
        *self.0.lock().unwrap() = Some(Some(LacksReviews { head, groups }));
    }

    /// Its judgement is old from now on.
    fn is_old(&self) {
        *self.0.lock().unwrap() = Some(None);
    }
}

impl TellsLacks for Judged {
    fn lacks(&self) -> BTreeMap<PullRequestRef, Option<LacksReviews>> {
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
