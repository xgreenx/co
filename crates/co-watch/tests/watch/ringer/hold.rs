//! What the owner's hold ends, and what it lets start again.

use std::collections::BTreeMap;

use co_fixtures::staff::held;
use co_watch::ring::{HELD, HOLD_GRACE, Ran, RingState, Wake, WakeEnd, Waking};
use jiff::Timestamp;

use crate::ring::{conversation, member};

use super::{Bench, CONVERSATION, NEWER, PEER, id};

/// `end_wakes`: under the owner's hold a tick rings and wakes nobody, and ends each wake whose claude runs, asked at
/// the first tick and killed at the first one [`HOLD_GRACE`] or more later, which `next` names: two ticks heard at
/// once, as one append to the staff log can give, kill nothing.
#[test]
fn the_owner_s_hold_ends_the_wakes_that_run_and_starts_none() {
    let bench = Bench::peer();
    bench.machine.starts(4242);
    let waking = Waking {
        unread: vec![id("M-200001")],
        claude: conversation(CONVERSATION),
        cwd: "/work".into(),
        held: false,
        held_at: None,
        pid: Some(4242),
        proc_start: Some("start 4242".into()),
        at: Some(Bench::now()),
        stopped: false,
    };
    let gone = Waking {
        unread: vec![id("M-200002")],
        claude: conversation(NEWER),
        pid: Some(5151),
        proc_start: Some("x".into()),
        ..waking.clone()
    };
    bench.left(&RingState {
        wakes: BTreeMap::from([(member(PEER), waking), (member("local_gone"), gone)]),
        ..RingState::default()
    });
    let ringer = bench.ringer();
    *bench.staff.hold.lock().unwrap() = true;
    bench.mail.owes("peer", &[("M-200003", false)]);
    assert_eq!(bench.claims(&ringer), Default::default());
    assert_eq!(
        *bench.machine.ended.lock().unwrap(),
        [(4242, false)],
        "asked first; a gone process is left"
    );
    assert!(bench.ring().wakes[&member(PEER)].held);
    bench.claims(&ringer);
    assert_eq!(*bench.machine.ended.lock().unwrap(), [(4242, false)], "no kill at once");
    let asked = Timestamp::from(Bench::now());
    assert_eq!(ringer.next(), Some(asked + HOLD_GRACE));
    *bench.hands.0.lock().unwrap() = HOLD_GRACE.as_secs();
    bench.claims(&ringer);
    assert_eq!(
        *bench.machine.ended.lock().unwrap(),
        [(4242, false), (4242, true)],
        "killed once the grace passed"
    );
    assert!(bench.doorbell.rung.lock().unwrap().is_empty());
    assert_eq!(bench.launched(), []);
}

/// A claimed wake launches nothing while the owner's hold stands, and its messages wake the member after the lift.
#[test]
fn a_wake_claimed_before_the_owner_s_hold_launches_nothing() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let tick = bench.claims(&ringer);
    *bench.staff.hold.lock().unwrap() = true;
    assert_eq!(ringer.run(&tick.wakes[0], &|| ()).unwrap(), Ran::Left(&HELD));
    *bench.staff.hold.lock().unwrap() = false;
    assert_eq!(bench.tick(&ringer).len(), 1, "the lift wakes it again");
}

/// A wake the hold ended failed because of the hold, not of itself: its member is woken again at the lift, with no
/// wait.
#[test]
fn a_wake_the_hold_ended_is_retried_at_once() {
    let bench = Bench::peer();
    let held = Waking {
        unread: vec![id("M-200001")],
        claude: conversation(CONVERSATION),
        cwd: "/work".into(),
        held: true,
        held_at: None,
        pid: None,
        proc_start: None,
        at: None,
        stopped: false,
    };
    bench.left(&RingState {
        woken: BTreeMap::from([(member(PEER), vec![id("M-200001")])]),
        wakes: BTreeMap::from([(member(PEER), held)]),
        ..RingState::default()
    });
    let ringer = bench.ringer();
    let wake = Wake {
        member: member(PEER),
        claude: conversation(CONVERSATION),
        cwd: "/work".into(),
        unread: vec![id("M-200001")],
    };
    bench
        .launch
        .ends
        .lock()
        .unwrap()
        .push_back(Err(WakeEnd::Failed("claude was killed".into())));
    assert!(matches!(
        ringer.run(&wake, &|| ()).unwrap(),
        Ran::Ended(WakeEnd::Failed(_))
    ));
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(bench.tick(&ringer).len(), 1);
}
