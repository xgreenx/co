//! A roster or session records that do not read: nobody is woken on a guess.

use std::collections::BTreeMap;

use co_fixtures::staff::held;
use co_watch::ring::{Ran, Tick, UNLISTED, UNREAD};

use crate::ring::member;

use super::{Bench, CONVERSATION, PEER, launched_earlier};

/// With no roster read, whether the owner's hold stands is unknown, so a tick wakes nobody, as Python's tick
/// stops on the roster's error; the next tick that reads it wakes the member.
#[test]
fn a_roster_that_does_not_read_wakes_nobody() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    *bench.staff.unread.lock().unwrap() = true;
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(bench.claims(&ringer), Default::default());
    assert_eq!(bench.ring().wakes, BTreeMap::new(), "nothing claimed");
    *bench.staff.unread.lock().unwrap() = false;
    assert_eq!(
        bench.tick(&ringer).len(),
        1,
        "a tick that reads the roster wakes the member"
    );
}

/// With no session records read, whether a member's session runs is unknown, so a tick rings and wakes nobody; the next
/// one that reads them rings the session. Break: take records that do not read for none, and the member is woken beside
/// its session.
#[test]
fn session_records_that_do_not_read_wake_nobody() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.machine.runs(7, Some(PEER), CONVERSATION);
    *bench.machine.unlisted.lock().unwrap() = true;
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(bench.claims(&ringer), Tick::default());
    assert_eq!(bench.ring().wakes, BTreeMap::new(), "nothing claimed");
    *bench.machine.unlisted.lock().unwrap() = false;
    let tick = bench.claims(&ringer);
    assert_eq!((tick.wakes.len(), tick.rung), (0, vec![member(PEER)]));
}

/// With no roster read, a tick ends no running wake either, where the owner's hold would.
#[test]
fn a_roster_that_does_not_read_ends_no_running_wake() {
    let bench = Bench::peer();
    bench.machine.starts(4242);
    bench.left(&launched_earlier());
    let ringer = bench.ringer();
    *bench.staff.unread.lock().unwrap() = true;
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(bench.claims(&ringer), Default::default());
    assert_eq!(*bench.machine.ended.lock().unwrap(), [], "no running wake ended");
    assert!(!bench.ring().wakes[&member(PEER)].held, "not marked as held");
}

/// A wake claimed before the roster stopped reading launches nothing, as Python's launch stops on the
/// roster's error.
#[test]
fn a_wake_claimed_before_the_roster_stopped_reading_launches_nothing() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let tick = bench.claims(&ringer);
    *bench.staff.unread.lock().unwrap() = true;
    assert_eq!(ringer.run(&tick.wakes[0], &|| ()).unwrap(), Ran::Left(UNREAD));
    assert_eq!(bench.launched(), []);
}

/// Break: take session records that do not read for none, and the wake starts beside the member's session.
#[test]
fn a_wake_claimed_before_the_session_records_stopped_reading_launches_nothing() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let tick = bench.claims(&ringer);
    *bench.machine.unlisted.lock().unwrap() = true;
    assert_eq!(ringer.run(&tick.wakes[0], &|| ()).unwrap(), Ran::Left(UNLISTED));
    assert_eq!(bench.launched(), []);
}
