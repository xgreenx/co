//! How a wake runs and ends, and when its member is woken again.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;

use co_fixtures::logs::Warnings;
use co_watch::ring::{LIVE, RETRY, Ran, RingState, WakeEnd};
use jiff::Timestamp;
use tracing::Level;

use crate::ring::member;

use super::{Bench, CONVERSATION, PEER, id};

/// `test_a_claimed_wake_whose_session_came_up_before_it_ran_launches_nothing`. Break: count its messages as woken for,
/// and a session that ends before it reads them leaves them unread for good.
#[test]
fn a_claimed_wake_whose_session_came_up_before_it_ran_launches_nothing() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let tick = bench.claims(&ringer);
    bench.machine.runs(77, Some(PEER), CONVERSATION);
    assert_eq!(ringer.run(&tick.wakes[0], &|| ()).unwrap(), Ran::Left(LIVE));
    assert_eq!(bench.launched(), []);
    bench.machine.records.lock().unwrap().clear();
    bench.machine.left(PEER, CONVERSATION);
    let tick = bench.claims(&ringer);
    let [wake] = tick.wakes.as_slice() else {
        panic!("the session ended before it read the message: {tick:?}");
    };
    assert_eq!(wake.unread, [id("M-200001")]);
}

/// `test_a_failed_wake_is_retried_after_the_backoff_and_never_counted_as_delivered`.
#[test]
fn a_failed_wake_is_retried_after_the_wait_and_never_counted_as_woken() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let failed = WakeEnd::Failed("claude exit 1: OAuth session expired".into());
    bench.launch.ends.lock().unwrap().push_back(Err(failed.clone()));
    let (ran, warned) = Warnings::at(Level::WARN, || bench.tick(&ringer));
    assert_eq!(ran[0].1, Ran::Ended(failed));
    assert!(warned.contains("OAuth session expired"), "{warned}");
    assert_eq!(bench.tick(&ringer), [], "not retried inside the wait");
    *bench.hands.0.lock().unwrap() = RETRY.as_secs();
    assert_eq!(bench.tick(&ringer)[0].1, Ran::Woke, "retried after it");
    assert_eq!(bench.launched().len(), 2);
}

/// `test_a_wake_cut_by_a_restart_wakes_its_member_again_at_once`.
#[test]
fn a_cut_wake_wakes_its_member_again_at_once() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let cut = WakeEnd::Cut("its result is unknown".into());
    bench.launch.ends.lock().unwrap().push_back(Err(cut.clone()));
    assert_eq!(bench.tick(&ringer)[0].1, Ran::Ended(cut));
    assert_eq!(bench.tick(&ringer)[0].1, Ran::Woke);
}

/// A started wake records its claude's pid and start while it runs, which the hold reads, and drops the wake once it
/// ended.
#[test]
fn a_started_wake_records_its_process_while_it_runs() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    *bench.launch.pid.lock().unwrap() = Some(4242);
    *bench.launch.peek.lock().unwrap() = Some(RingState::file(&bench.home()));
    bench.machine.starts(4242);
    bench.tick(&ringer);
    let seen = bench.launch.seen.lock().unwrap().take().unwrap();
    let running = &seen.wakes[&member(PEER)];
    assert_eq!(
        (running.pid, running.proc_start.as_deref(), running.at),
        (Some(4242), Some("start 4242"), Some(Bench::now()))
    );
    let ended = bench.ring();
    assert_eq!(ended.wakes, BTreeMap::new());
    assert_eq!(ended.woken[&member(PEER)], [id("M-200001")]);
}

/// A tick whose save fails keeps none of its claims, so the next tick claims them again.
#[test]
fn a_tick_whose_save_fails_keeps_no_claim() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let watcher = bench.home().watcher();
    fs::set_permissions(&watcher, fs::Permissions::from_mode(0o500)).unwrap();
    let failed = ringer.tick(bench.mail.due().as_deref());
    fs::set_permissions(&watcher, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(failed.is_err());
    assert_eq!(bench.tick(&ringer)[0].0.unread, [id("M-200001")]);
}

/// A failed wake's member is woken again at its retry, which the loop waits for.
#[test]
fn a_failed_wakes_retry_is_the_next_timed_rule() {
    let bench = Bench::peer();
    bench
        .launch
        .ends
        .lock()
        .unwrap()
        .push_back(Err(WakeEnd::Failed("claude exit 1".into())));
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    bench.tick(&ringer);
    assert_eq!(ringer.next(), Some(Timestamp::from(Bench::now()) + RETRY));
}
