//! The wakes an earlier ringer left.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;

use co_watch::ring::{RETRY, Ran, RingState, Tick, WAKE_LIMIT, WakeEnd};
use jiff::{SignedDuration, Timestamp};

use crate::ring::member;

use super::{Bench, CONVERSATION, PEER, id, launched_earlier};

/// `ring.json` as a ringer left it whose wake has run past [`WAKE_LIMIT`].
fn launched_past_the_limit() -> RingState {
    let mut earlier = launched_earlier();
    if let Some(waking) = earlier.wakes.get_mut(&member(PEER)) {
        waking.at = Some(Bench::now() - (WAKE_LIMIT + SignedDuration::from_secs(1)).unsigned_abs());
    }
    earlier
}

/// A wake an earlier ringer claimed and never launched, as when launchd restarted it between the claim
/// and the launch, wakes its member again at the next ringer's first tick.
#[test]
fn a_wake_claimed_by_a_ringer_that_stopped_before_its_launch_wakes_its_member_again() {
    let bench = Bench::peer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let claimed = bench.claims(&bench.ringer());
    assert_eq!(claimed.wakes.len(), 1);
    let ringer = bench.ringer();
    assert_eq!(bench.tick(&ringer).len(), 1);
    assert_eq!(bench.launched(), [(CONVERSATION.into(), vec![id("M-200001")])]);
    assert_eq!(
        *bench.launch.asked.lock().unwrap(),
        [],
        "no launch, so no transcript to read"
    );
}

/// An earlier ringer's wake whose claude ended while no ringer ran ends as its transcript says: one that answered
/// counts its messages woken.
#[test]
fn an_earlier_ringer_s_wake_that_ended_well_counts_its_messages_woken() {
    let bench = Bench::peer();
    bench.left(&launched_earlier());
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(bench.tick(&ringer), []);
    assert_eq!(*bench.launch.asked.lock().unwrap(), [member(PEER)]);
    assert_eq!(bench.ring().wakes, BTreeMap::new());
    bench.mail.owes("peer", &[("M-200001", false), ("M-200002", false)]);
    let claimed = bench.claims(&ringer);
    assert_eq!(claimed.wakes[0].unread, [id("M-200002")]);
    assert_eq!(
        bench.claims(&ringer),
        Default::default(),
        "this ringer's own claim stands"
    );
    assert_eq!(ringer.run(&claimed.wakes[0], &|| ()).unwrap(), Ran::Woke);
    assert_eq!(*bench.launch.asked.lock().unwrap(), [member(PEER)]);
}

/// An earlier ringer's wake that failed waits as a failed wake of this one does.
#[test]
fn an_earlier_ringer_s_wake_that_failed_wakes_its_member_after_the_wait() {
    let bench = Bench::peer();
    bench.left(&launched_earlier());
    *bench.launch.ended.lock().unwrap() = Some(WakeEnd::Failed("claude exit 1".into()));
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(bench.tick(&ringer), []);
    *bench.hands.0.lock().unwrap() = RETRY.as_secs();
    assert_eq!(bench.tick(&ringer)[0].0.unread, [id("M-200001")]);
}

/// An earlier ringer's wake whose claude still runs keeps its member until that claude ends.
#[test]
fn an_earlier_ringer_s_wake_whose_claude_runs_keeps_its_member_until_it_ends() {
    let bench = Bench::peer();
    bench.left(&launched_earlier());
    bench.machine.starts(4242);
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false), ("M-200002", false)]);
    assert_eq!(bench.tick(&ringer), []);
    assert_eq!(*bench.launch.asked.lock().unwrap(), []);
    bench.machine.running.lock().unwrap().clear();
    *bench.launch.ended.lock().unwrap() = Some(WakeEnd::Cut("its result is unknown".into()));
    assert_eq!(bench.tick(&ringer)[0].0.unread, [id("M-200001"), id("M-200002")]);
}

/// Python's `take_over`: an earlier ringer's wake whose claude runs past [`WAKE_LIMIT`] is killed, and once it exited
/// it fails as stopped, with no transcript read, so its member waits [`RETRY`].
#[test]
fn an_earlier_ringer_s_wake_past_the_limit_is_killed_and_fails() {
    let bench = Bench::peer();
    bench.left(&launched_past_the_limit());
    bench.machine.starts(4242);
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false), ("M-200002", false)]);
    assert_eq!(bench.tick(&ringer), []);
    assert_eq!(*bench.machine.ended.lock().unwrap(), [(4242, true)]);
    assert!(bench.ring().wakes[&member(PEER)].stopped);
    bench.machine.running.lock().unwrap().clear();
    assert_eq!(bench.tick(&ringer), [], "failed: it waits");
    assert_eq!(
        *bench.launch.asked.lock().unwrap(),
        [],
        "a stopped claude printed no result"
    );
    *bench.hands.0.lock().unwrap() = RETRY.as_secs();
    assert_eq!(bench.tick(&ringer)[0].0.unread, [id("M-200001"), id("M-200002")]);
}

/// An earlier ringer's wake whose claude runs within [`WAKE_LIMIT`] is left to run.
#[test]
fn an_earlier_ringer_s_wake_within_the_limit_is_left_to_run() {
    let bench = Bench::peer();
    bench.left(&launched_earlier());
    bench.machine.starts(4242);
    *bench.hands.0.lock().unwrap() = WAKE_LIMIT.as_secs() - 1;
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200002", false)]);
    assert_eq!(bench.tick(&ringer), []);
    assert_eq!(*bench.machine.ended.lock().unwrap(), []);
}

/// The kill of a wake past [`WAKE_LIMIT`] is saved before it is sent, as Python's `_update(stopped=True)`
/// comes before its `os.kill`, so a ringer that stops right after still fails that wake rather than waking its member
/// again at once.
#[test]
fn a_kill_past_the_limit_is_saved_before_it_is_sent() {
    let bench = Bench::peer();
    bench.left(&launched_past_the_limit());
    bench.machine.starts(4242);
    *bench.mail.1.lock().unwrap() = true;
    assert_eq!(bench.claims(&bench.ringer()), Tick::default());
    assert_eq!(*bench.machine.ended.lock().unwrap(), [(4242, true)]);
    assert!(bench.ring().wakes[&member(PEER)].stopped);
    bench.machine.running.lock().unwrap().clear();
    *bench.mail.1.lock().unwrap() = false;
    bench.mail.owes("peer", &[("M-200001", false)]);
    *bench.launch.ended.lock().unwrap() = Some(WakeEnd::Cut("a killed claude printed nothing".into()));
    let ringer = bench.ringer();
    assert_eq!(bench.tick(&ringer), [], "failed as stopped: it waits");
    assert_eq!(*bench.launch.asked.lock().unwrap(), []);
}

/// A kill whose stop cannot be saved waits for a tick that can save it.
#[test]
fn a_kill_whose_stop_cannot_be_saved_waits_for_one_that_can() {
    let bench = Bench::peer();
    bench.left(&launched_past_the_limit());
    bench.machine.starts(4242);
    let ringer = bench.ringer();
    let watcher = bench.home().watcher();
    fs::set_permissions(&watcher, fs::Permissions::from_mode(0o500)).unwrap();
    let unsaved = ringer.tick(bench.mail.due().as_deref());
    fs::set_permissions(&watcher, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(unsaved.is_err());
    assert_eq!(*bench.machine.ended.lock().unwrap(), []);
    bench.claims(&ringer);
    assert_eq!(*bench.machine.ended.lock().unwrap(), [(4242, true)]);
}

/// An earlier ringer's wake settled by a tick the daemon gave no answer for is saved ended, so the next
/// ringer does not settle it again.
#[test]
fn an_earlier_wake_settled_by_a_tick_with_no_answer_is_saved_ended() {
    let bench = Bench::peer();
    bench.left(&launched_earlier());
    *bench.mail.1.lock().unwrap() = true;
    assert_eq!(bench.claims(&bench.ringer()), Tick::default());
    assert_eq!(*bench.launch.asked.lock().unwrap(), [member(PEER)]);
    assert_eq!(bench.ring().wakes, BTreeMap::new());
}

/// The loop waits for the first timed rule ahead: a running wake's time limit.
#[test]
fn a_running_wakes_time_limit_is_the_next_timed_rule() {
    let bench = Bench::peer();
    assert_eq!(bench.ringer().next(), None, "nothing timed");
    bench.left(&launched_earlier());
    let started = Timestamp::from(Bench::now());
    assert_eq!(
        bench.ringer().next(),
        Some(started + WAKE_LIMIT),
        "the wake's time limit"
    );
}

/// The loop watches the exit of each wake an earlier ringer left that still runs, by the pid and start it recorded.
#[test]
fn an_earlier_wake_is_adopted_while_its_claude_runs() {
    let bench = Bench::peer();
    bench.left(&launched_earlier());
    assert_eq!(bench.ringer().adopted(), [], "its claude is gone");
    bench.machine.starts(4242);
    assert_eq!(bench.ringer().adopted(), [(4242, "start 4242".to_owned())]);
    bench
        .machine
        .running
        .lock()
        .unwrap()
        .insert(4242, "a later process".into());
    assert_eq!(bench.ringer().adopted(), [], "a reused pid");
}
