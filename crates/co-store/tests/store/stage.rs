//! How far a row is, by its state and its requests.

use co_core::PullRequestRef;
use co_store::{
    Comes,
    Does,
    Mover,
    Need,
    Needed,
    Next,
    OwnerCell,
    OwnerWords,
    Requested,
    RowRequest,
    RowState,
    Served,
    Stage,
    Stands,
    Stood,
    Wait,
    steps::OpenStep,
};

pub(crate) fn requests(stands: &[Requested]) -> Vec<RowRequest> {
    let pr: PullRequestRef = "https://github.com/ada/company/pull/9"
        .parse()
        .expect("a link");
    let of = |stands: &Requested| RowRequest {
        pr: pr.clone(),
        stands: stands.clone(),
    };
    stands.iter().map(of).collect()
}

fn open(mover: Mover) -> Requested {
    Requested::Open(mover)
}

fn needed(name: &str, stands: Stands) -> Needed {
    Needed {
        need: Need::of(name),
        stands,
    }
}

fn lead() -> Mover {
    Mover::Reviewers(vec![vec!["team-lead".to_owned()]])
}

/// Each way a taken row's requests can stand, and the two words of it that people read. Breaks, each red here: read a
/// draft as a review; count a failed check after the approves; pass over a check that still runs; take what merged for
/// live.
#[test]
fn a_taken_row_is_as_far_as_its_requests() {
    let taken = RowState::Taken("ada");
    for (stands, stage, next) in [
        (vec![], Stage::Working, "is being written"),
        (
            vec![Requested::Draft],
            Stage::Working,
            "is a draft that its member finishes",
        ),
        (
            vec![Requested::InLine],
            Stage::Waiting,
            "is finished, waits for a place",
        ),
        (
            vec![Requested::TakenIn { draft: true }],
            Stage::InReview,
            "the request that took it in",
        ),
        (
            vec![open(Mover::Author(Does::Mend))],
            Stage::Working,
            "a check failed",
        ),
        (
            vec![open(Mover::Author(Does::Answer))],
            Stage::InReview,
            "makes the changes that a reviewer asked for",
        ),
        (
            vec![open(lead())],
            Stage::InReview,
            "waits for the approval of a team-lead",
        ),
        (
            vec![open(Mover::Reviewers(vec![]))],
            Stage::InReview,
            "waits for a reviewer to approve",
        ),
        (
            vec![open(Mover::Nobody(Comes::Checks))],
            Stage::InReview,
            "checks still run",
        ),
        (
            vec![open(Mover::Nobody(Comes::Merge))],
            Stage::ReadyToMerge,
            "is approved, is merged next",
        ),
        (
            vec![open(Mover::Owner)],
            Stage::ReadyToMerge,
            "is approved, is merged next",
        ),
        (
            vec![open(Mover::Author(Does::Solve))],
            Stage::Working,
            "conflicts with the branch it goes into",
        ),
        (
            vec![open(Mover::Author(Does::HandIn))],
            Stage::InReview,
            "its member hands it in",
        ),
        (
            vec![open(Mover::Lead)],
            Stage::InReview,
            "waits for the approval of a team-lead",
        ),
        (
            vec![open(Mover::Holder)],
            Stage::Waiting,
            "is held by a member",
        ),
        (
            vec![open(Mover::Nobody(Comes::Base))],
            Stage::Waiting,
            "waits for a run that passes",
        ),
        (
            vec![Requested::Merged(Served::Lacking)],
            Stage::Unreleased,
            "is merged, waits for the next version of co",
        ),
        (
            vec![Requested::Merged(Served::Untold)],
            Stage::Merged,
            "is merged and ends by itself",
        ),
        (
            vec![Requested::Merged(Served::Held)],
            Stage::Live,
            "is live",
        ),
    ] {
        let found = Next::of(&taken, &requests(&stands), None);
        assert_eq!(found.stage(), stage, "{stands:?}");
        assert!(found.to_string().contains(next), "{stands:?}: {found}");
    }
}

/// The request furthest behind says the stage. Break: take the first one, or the one furthest ahead.
#[test]
fn the_request_furthest_behind_says_the_stage() {
    let live = Requested::Merged(Served::Held);
    let untold = Requested::Merged(Served::Untold);
    let ready = open(Mover::Nobody(Comes::Merge));
    for (stands, stage) in [
        (
            vec![
                live.clone(),
                untold.clone(),
                Requested::Merged(Served::Lacking),
            ],
            Stage::Unreleased,
        ),
        (vec![live.clone(), untold], Stage::Merged),
        (vec![live.clone(), Requested::Draft], Stage::Working),
        (vec![live, ready.clone()], Stage::ReadyToMerge),
        (vec![Requested::Draft, ready.clone()], Stage::ReadyToMerge),
        (vec![ready.clone(), open(lead())], Stage::InReview),
        (vec![ready, open(Mover::Author(Does::Mend))], Stage::Working),
    ] {
        let taken = RowState::Taken("ada");
        assert_eq!(
            Next::of(&taken, &requests(&stands), None).stage(),
            stage,
            "{stands:?}"
        );
    }
}

/// The next step of a waiting row names its cause, and who ends it where `co` does not see its end. Breaks: take each cause
/// for one that it follows, or none; or call a dropped row one that the plan never had.
#[test]
fn a_wait_says_whether_co_follows_its_cause() {
    let door = || needed("Door", Stands::Open);
    for (wait, next) in [
        (Wait::For(vec![door()]), "waits for `Door`"),
        (
            Wait::For(vec![door(), needed("Sign", Stands::Unknown)]),
            "waits for `Door`, `Sign` (no such row); the plan names a row it doesn't have, which its team lead mends",
        ),
        (
            Wait::For(vec![needed("Door", Stands::Dropped)]),
            "waits for `Door` (dropped); that never comes now, so its team lead changes the plan",
        ),
        (
            Wait::State("held (until run 128)".to_owned()),
            "is held (until run 128)",
        ),
    ] {
        let state = RowState::Waits {
            wait: wait.clone(),
            by: None,
        };
        let found = Next::of(&state, &[], None);
        assert_eq!(
            (found.to_string().as_str(), &found),
            (next, &Next::Come(wait))
        );
    }
}

/// The owner reads neither a name that only the plan knows, nor what a member has to do or build. Breaks, in
/// `Next::for_owner()`: give what the members read of a wait, of a hold that `co` does not follow, or of a step; or pass
/// over the stop.
#[test]
fn the_owner_reads_how_a_row_stands_without_our_own_words() {
    let door = Needed {
        need: Need::of("Door"),
        stands: Stands::Open,
    };
    let waits = Next::Come(Wait::For(vec![door]));
    let held = Next::Come(Wait::State("held: the key".to_owned()));
    let build = Next::Build(OpenStep {
        number: 2,
        all: 3,
        text: "Build it".parse().expect("a step"),
    });
    let groups = [vec!["developer"], vec!["architect", "team-lead"]];
    let approve = Next::Approve(
        groups
            .map(|group| group.into_iter().map(str::to_owned).collect())
            .to_vec(),
    );
    for (next, says, lists) in [
        (waits.clone(), "waits for", true),
        (
            waits.stopped(),
            "Stopped by you. Before that it waited for",
            true,
        ),
        (held.clone(), "is held: the key", false),
        (
            held.stopped(),
            "Stopped by you. Before that it was held: the key",
            false,
        ),
        (build, "is being written, step 2 of 3", false),
        (
            approve,
            "waits for the approval of a developer and an architect or a team-lead",
            false,
        ),
        (Next::Write, "is being written", false),
    ] {
        let words = OwnerWords {
            says: says.to_owned(),
            lists,
        };
        assert_eq!(next.for_owner(), words);
    }
}

/// The owner reads of a stopped row how it stood, as something past. Break: give what the row says while it goes on.
#[test]
fn a_stopped_row_says_how_it_stood() {
    let approve = |groups: &[&str]| {
        Next::Approve(groups.iter().map(|role| vec![(*role).to_owned()]).collect())
    };
    let build = Next::Build(OpenStep {
        number: 2,
        all: 3,
        text: "Build it".parse().expect("a step"),
    });
    for (next, stood) in [
        (
            Next::Begin("ada may begin it".to_owned()),
            "nobody had begun it",
        ),
        (Next::Write, "it was being written"),
        (build, "it was being written, step 2 of 3"),
        (Next::Finish, "it was a draft, not finished yet"),
        (
            Next::Place,
            "it was finished and waited for a place among the requests in review",
        ),
        (
            Next::Theirs,
            "it was finished and went on with the request that took it in",
        ),
        (Next::Mend, "a check had failed, and it was being mended"),
        (
            Next::Answer,
            "a reviewer had asked for changes, and they were being made",
        ),
        (
            approve(&[]),
            "it waited for a reviewer to approve its newest version",
        ),
        (
            approve(&["developer"]),
            "it waited for the approval of a developer",
        ),
        (Next::Check, "it was approved, and its checks still ran"),
        (Next::Merge, "it was approved, to be merged next"),
        (
            Next::Serve,
            "it was merged and waited for the next version of co",
        ),
        (Next::Confirm, "it was merged, to end by itself"),
        (Next::Look, "it was live"),
    ] {
        let words = OwnerWords {
            says: format!("Stopped by you. Before that {stood}"),
            lists: false,
        };
        assert_eq!(next.stopped().for_owner(), words);
    }
}

/// Each form of an owner cell says who may begin the row. Break: show the cell as the plan writes it.
#[test]
fn a_row_to_begin_says_who_may() {
    for (cell, says) in [
        (
            Some(OwnerCell::Free("developer")),
            "any free developer may begin it",
        ),
        (Some(OwnerCell::Wish("ada")), "ada may begin it"),
        (
            Some(OwnerCell::Only(vec!["ada", "bob"])),
            "only ada or bob may begin it",
        ),
        (None, "its plan names nobody who may begin it"),
    ] {
        assert_eq!(
            Next::of(&RowState::Ready(cell), &[], None).to_string(),
            says
        );
    }
}

/// A row that nobody can go on with says so, but for an open request of one that waits, and a stop says what it stopped. Breaks:
/// say a stopped row's wait alone; or pass over a request that is open.
#[test]
fn a_row_that_stands_still_says_why() {
    let draft = requests(&[Requested::Draft]);
    let wait = RowState::Waits {
        wait: Wait::State("held: the key".to_owned()),
        by: Some("ada"),
    };
    let ready = RowState::Ready(Some(OwnerCell::Free("developer")));

    let merged = requests(&[Requested::Merged(Served::Held)]);
    let waits = Next::of(&wait, &merged, None);
    assert_eq!(
        (waits.stage(), waits.to_string().as_str()),
        (
            Stage::Waiting,
            "is held: the key; co does not see that happen, so the row's owner tells it when it has"
        )
    );
    let next = "goes on once the owner lifts the stop; it stood at: waiting: is held: the key; co does not see that happen, so the row's owner tells it when it has";
    let stopped = waits.stopped();
    assert_eq!(
        (stopped.stage(), stopped.to_string().as_str()),
        (Stage::Stopped, next)
    );
    assert_eq!(stopped.clone().stopped(), stopped);
    assert_eq!(Next::of(&wait, &draft, None), Next::Finish);

    let begins = Next::of(&ready, &[], None);
    assert_eq!(begins.stage(), Stage::NotStarted);
    assert_eq!(begins.to_string(), "any free developer may begin it");
    assert_eq!(Next::of(&ready, &draft, None).stage(), Stage::Working);
    assert_eq!(begins.clone().stopped(), Next::Lift(Box::new(begins)));

    let held = Next::of(&RowState::Held("held for the key".to_owned()), &draft, None);
    assert_eq!(
        (held.stage(), held.to_string().as_str()),
        (
            Stage::Waiting,
            "is held for the key; co does not see that happen, so the row's owner tells it when it has"
        )
    );
}

/// What leaves a member something to write: a piece not begun, one without a request, one that a check or a reviewer sent
/// back, and a draft, also beside a request in review. What waits for others or for a place doesn't. Breaks: count a request in review, or
/// one that merged, as written; ask the request that comes next alone; or go by the requests of a row that waits for another.
#[test]
fn a_member_writes_where_nobody_else_is_awaited() {
    let taken = RowState::Taken("ada");
    let waits = RowState::Waits {
        wait: Wait::For(vec![needed("Door", Stands::Open)]),
        by: Some("ada"),
    };
    for (stands, writes) in [
        (vec![], true),
        (vec![open(Mover::Author(Does::Mend))], true),
        (vec![open(Mover::Author(Does::Answer))], true),
        (vec![open(Mover::Author(Does::HandIn))], true),
        (vec![Requested::Draft], true),
        (vec![open(lead()), Requested::Draft], true),
        (
            vec![Requested::Merged(Served::Lacking), Requested::Draft],
            true,
        ),
        (vec![Requested::InLine, Requested::Draft], true),
        (vec![Requested::InLine], false),
        (vec![Requested::TakenIn { draft: false }], false),
        (vec![open(lead())], false),
        (vec![open(Mover::Nobody(Comes::Checks))], false),
        (vec![open(Mover::Nobody(Comes::Merge))], false),
        (vec![Requested::Merged(Served::Lacking)], false),
        (vec![Requested::Merged(Served::Untold)], false),
        (vec![Requested::Merged(Served::Held)], false),
    ] {
        let requests = requests(&stands);
        let mut stood = Stood::of(&taken, &requests, None, None);
        assert_eq!(stood.writes(&requests), writes, "{stands:?}");
        let waits = Stood::of(&waits, &requests, None, None);
        assert!(!waits.writes(&requests), "{stands:?}, and it waits");
        stood.next = stood.next.stopped();
        assert!(!stood.writes(&requests), "{stands:?}");
    }
}
