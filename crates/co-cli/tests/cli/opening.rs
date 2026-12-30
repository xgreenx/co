//! What the daemon opens for the chat of a reader, and whose requests its own count as meanwhile.

use std::{
    error::Error,
    process,
    sync::Arc,
};

use co_cli::cmd::daemon::opening::{
    OwnSeat,
    Reader,
    TakesReviews,
    WithOwnSeat,
};
use co_core::{
    Build,
    ChangeName,
    Env,
    Refusal,
    daemon::Caller,
};
use co_messages::{
    answer::Identify,
    envelope::Asking,
    messages::record::{
        Record,
        Sent,
    },
    msg::runs::Runs,
};
use co_store::{
    action::Action,
    roster::{
        Began,
        Change,
        Holds,
        Roster,
    },
};
use co_sys::Process;
use co_watch::conversations::exchange::{
    Came,
    Opens as _,
};

use crate::{
    exchanged::{
        BEGAN,
        Case,
        DEV,
        Outcome,
        RUNS,
    },
    hearing::Company,
};

/// The author of the change that is reviewed.
const PEER: &str = "local_peer";
/// When the seat of its review was taken.
const TOOK: &str = "2026-01-01T08:00:00+00:00";

/// Knows nobody.
struct Nobody;

impl Identify for Nobody {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        Err(Refusal::new("nobody"))
    }
}

/// Breaks: take any other process for the member, or one that has the daemon's pid after it; or leave the member the seat
/// once the command is over.
#[test]
fn the_daemon_asks_as_a_member_only_while_it_runs_their_command()
-> Result<(), Box<dyn Error>> {
    let seat = OwnSeat::default();
    let named = WithOwnSeat {
        seat: seat.clone(),
        others: Arc::new(Nobody),
    };
    let pid = process::id().cast_signed();
    let version = Process(pid).version().ok_or("this process runs")?;
    let own = Caller {
        pid,
        pid_version: version,
    };
    let later = Caller {
        pid,
        pid_version: version.wrapping_add(1),
    };
    let above = Caller {
        pid: 1,
        pid_version: version,
    };
    let asking = Asking {
        name: "dry-peer".parse()?,
        member: "local_peer".parse()?,
        session: "local_peer".parse()?,
    };
    let roster = Roster::default();
    assert!(named.asking(&own).is_err());
    seat.during(asking.clone(), "c-1".to_owned(), || {
        assert_eq!(named.asking(&own).ok(), Some(asking.clone()));
        assert_eq!(named.conversation(&own, &roster).as_deref(), Some("c-1"));
        for other in [&later, &above] {
            assert!(named.asking(other).is_err());
            assert_eq!(named.conversation(other, &roster), None);
        }
    });
    assert!(named.asking(&own).is_err());
    assert_eq!(named.conversation(&own, &roster), None);
    Ok(())
}

/// The daemon's own opener over `case`, whose member has the seat of the review of `change`.
fn opener(case: &Case, change: &ChangeName) -> Outcome<TakesReviews> {
    case.has_seats_of(change, PEER, &[TOOK.parse()?])?;
    let seats = case.seat_takes()?;
    let env = [("HOME", case.home.path()), ("CO_STORE", case.folder.root())];
    let env = env.map(|(name, value)| (name.into(), value.into()));
    Ok(TakesReviews {
        runs: Runs {
            room: Arc::clone(&case.room),
            staff: Arc::clone(&case.staff),
            seats: Arc::new(seats.clone()),
            turn: Arc::default(),
        },
        seats,
        reader: Reader {
            store: Arc::clone(case.folder.shared()),
            build: Build::at(case.folder.suite().root().join("settings")),
            env: Env(env.into_iter().collect()),
        },
        seat: OwnSeat::default(),
    })
}

/// The chat of the member that came to the review `action`.
fn came(action: &Action) -> Came<'_> {
    Came {
        session: DEV,
        conversation: RUNS,
        folder: "/work/dev",
        action,
    }
}

/// Breaks: leave out the asks that wait at the review; count an opening that was not laid as the reader's first take, or one
/// that was laid as none; or have one that is opened again after a stop cost the reader the time that it may ask for.
#[test]
fn a_review_is_opened_with_its_asks_and_costs_its_reader_no_time() -> Outcome {
    let case = Case::open()?;
    let change: ChangeName = "C-0001".parse()?;
    let action = Action::review("developer", change.clone());
    case.logs(Change::Began(Began {
        at: BEGAN.parse()?,
        session: DEV.to_owned(),
        conversation: RUNS.to_owned(),
        empty: true,
    }))?;
    case.logs(Change::Holds(Holds {
        at: BEGAN.parse()?,
        session: DEV.to_owned(),
        conversation: RUNS.to_owned(),
        actions: vec![action.clone()],
        begun: true,
        given: vec![action.clone()],
    }))?;
    let opener = opener(&case, &change)?;
    let id = case.room.read(|mailroom| mailroom.next_id());
    let ask = Sent {
        id,
        asks_back: true,
        ..Company::sent(PEER, "Does the page need a title?").at_piece(&action)
    };
    case.room.add(vec![Record::Sent(ask)])?;
    opener.runs.tell()?;
    assert_eq!(case.room.mark_read(DEV, &[id], BEGAN.parse()?)?, [id]);

    let asking = Asking {
        name: "dry-developer".parse()?,
        member: DEV.parse()?,
        session: DEV.parse()?,
    };
    let takes = || {
        let taken = opener
            .seats
            .take(&asking, &RUNS.to_owned(), Some(change.clone()));
        taken.map(|taken| taken.said).map_err(|why| why.to_string())
    };
    let opened = opener.opens(came(&action))?;
    let [call] = &opened.calls[..] else {
        return Err(format!("{:?}", opened.calls).into());
    };
    assert_eq!(call.command, "co change take C-0001");
    assert!(
        call.printed.contains("Does the page need a title?"),
        "{}",
        call.printed
    );
    drop(opened);

    let longer = Ok(format!("{change} stays yours."));
    let first = opener.opens(came(&action))?;
    assert!(
        !first.calls[0].printed.contains("stays yours"),
        "nothing was laid before: {}",
        first.calls[0].printed
    );
    (first.lands)(1)?;
    drop(opener.opens(came(&action))?);
    assert_eq!(takes(), longer, "it stands there");
    assert!(takes().is_err(), "it is asked once");
    Ok(())
}

/// Break: lay a review into a conversation that knows other work, though its chat goes on with it in another one.
#[test]
fn a_review_that_goes_on_elsewhere_is_not_opened() -> Outcome {
    let case = Case::open()?;
    case.runs()?;
    let change: ChangeName = "C-0001".parse()?;
    let action = Action::review("developer", change.clone());
    let opener = opener(&case, &change)?;
    let Err(why) = opener.opens(came(&action)) else {
        return Err("it is opened".into());
    };
    assert!(
        why.to_string().ends_with("goes on in another conversation"),
        "{why}"
    );
    Ok(())
}
