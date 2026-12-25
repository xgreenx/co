//! How far a row is, by its state and its requests.

use co_core::PullRequestRef;
use co_github::Checks;
use co_store::{Lacks, Need, Needed, Next, OwnerCell, Requested, RowRequest, RowState, Served, Stage, Stands, Wait};

fn requests(stands: &[Requested]) -> Vec<RowRequest> {
    let pr: PullRequestRef = "https://github.com/ada/company/pull/9".parse().expect("a link");
    let of = |stands: &Requested| RowRequest {
        pr: pr.clone(),
        stands: stands.clone(),
    };
    stands.iter().map(of).collect()
}

fn open(checks: Checks, lacks: Lacks) -> Requested {
    Requested::Open { checks, lacks }
}

fn lead() -> Lacks {
    Lacks::Approves(vec![vec!["team-lead".to_owned()]])
}

/// Each way a taken row's requests can stand, and the two words of it that people read. Breaks, each red here: read a
/// draft as a review; count a failed check after the approves; pass over a check that still runs; take what merged for
/// live.
#[test]
fn a_taken_row_is_as_far_as_its_requests() {
    let taken = RowState::Taken("ada");
    for (stands, stage, next) in [
        (vec![], Stage::Working, "opens a request"),
        (vec![Requested::Draft], Stage::Working, "makes the draft ready"),
        (
            vec![open(Checks::Failing, lead())],
            Stage::Working,
            "mends a failed check",
        ),
        (
            vec![open(Checks::Passing, Lacks::Changes)],
            Stage::InReview,
            "answers the changes",
        ),
        (
            vec![open(Checks::Pending, lead())],
            Stage::InReview,
            "approves by team-lead",
        ),
        (
            vec![open(Checks::Passing, Lacks::Approves(vec![]))],
            Stage::InReview,
            "a reviewer approves",
        ),
        (
            vec![open(Checks::Pending, Lacks::Nothing)],
            Stage::InReview,
            "checks still run",
        ),
        (
            vec![open(Checks::Passing, Lacks::Nothing)],
            Stage::ReadyToMerge,
            "the merge",
        ),
        (
            vec![open(Checks::None, Lacks::Nothing)],
            Stage::ReadyToMerge,
            "the merge",
        ),
        (vec![Requested::Merged(Served::Lacking)], Stage::Unreleased, "a version"),
        (
            vec![Requested::Merged(Served::Untold)],
            Stage::Merged,
            "looks whether it serves",
        ),
        (vec![Requested::Merged(Served::Held)], Stage::Live, "looks at it live"),
    ] {
        let found = Next::of(&taken, &requests(&stands));
        assert_eq!(found.stage(), stage, "{stands:?}");
        assert!(found.to_string().contains(next), "{stands:?}: {found}");
    }
}

/// The request furthest behind says the stage. Break: take the first one, or the one furthest ahead.
#[test]
fn the_request_furthest_behind_says_the_stage() {
    let live = Requested::Merged(Served::Held);
    let untold = Requested::Merged(Served::Untold);
    let ready = open(Checks::Passing, Lacks::Nothing);
    for (stands, stage) in [
        (
            vec![live.clone(), untold.clone(), Requested::Merged(Served::Lacking)],
            Stage::Unreleased,
        ),
        (vec![live.clone(), untold], Stage::Merged),
        (vec![live.clone(), Requested::Draft], Stage::Working),
        (vec![live, ready.clone()], Stage::ReadyToMerge),
        (vec![Requested::Draft, ready.clone()], Stage::ReadyToMerge),
        (vec![ready.clone(), open(Checks::Passing, lead())], Stage::InReview),
        (vec![ready, open(Checks::Failing, Lacks::Nothing)], Stage::Working),
    ] {
        let taken = RowState::Taken("ada");
        assert_eq!(Next::of(&taken, &requests(&stands)).stage(), stage, "{stands:?}");
    }
}

/// The next step of a waiting row names its cause, and says where `co` cannot tell its end. Break: take each cause for one
/// that it follows, or none.
#[test]
fn a_wait_says_whether_co_follows_its_cause() {
    let needed = |name: &str, stands: Stands| Needed {
        need: Need::of(name),
        stands,
    };
    let door = || needed("Door", Stands::Open);
    for (wait, next) in [
        (Wait::For(vec![door()]), "waits for `Door`"),
        (
            Wait::For(vec![door(), needed("Sign", Stands::Unknown)]),
            "waits for `Door`, `Sign` (no such row); co cannot follow that",
        ),
        (
            Wait::State("held (until 2026-12-27)".to_owned()),
            "is held (until 2026-12-27)",
        ),
    ] {
        let state = RowState::Waits {
            wait: wait.clone(),
            by: None,
        };
        let found = Next::of(&state, &[]);
        assert_eq!((found.to_string().as_str(), &found), (next, &Next::Come(wait)));
    }
}

/// A row that nobody can go on with says so whatever its requests are, and a stop leaves a waiting row waiting. Breaks:
/// ask the requests first; stop a row that waits.
#[test]
fn a_row_that_stands_still_says_why() {
    let draft = requests(&[Requested::Draft]);
    let wait = RowState::Waits {
        wait: Wait::State("held: the key".to_owned()),
        by: Some("ada"),
    };
    let ready = RowState::Ready(Some(OwnerCell::Free("developer")));

    let waits = Next::of(&wait, &draft);
    assert_eq!(
        (waits.stage(), waits.to_string().as_str()),
        (Stage::Waiting, "is held: the key; co cannot follow that")
    );
    assert_eq!(waits.clone().stopped(), waits);

    let begins = Next::of(&ready, &[]);
    assert_eq!(begins.stage(), Stage::NotStarted);
    assert_eq!(begins.to_string(), "is ready for free (developer)");
    assert_eq!(Next::of(&ready, &draft).stage(), Stage::Working);
    assert_eq!(begins.stopped(), Next::Lift(Stage::NotStarted));

    let held = Next::of(&RowState::Held("held for the key".to_owned()), &draft);
    assert_eq!(
        (held.stage(), held.to_string().as_str()),
        (Stage::Waiting, "is held for the key; co cannot follow that")
    );
}
