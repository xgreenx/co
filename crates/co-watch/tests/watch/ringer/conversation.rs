//! Which conversation a member is woken in.

use std::collections::BTreeSet;
use std::fs;
use std::sync::Arc;

use co_fixtures::member_name;
use co_watch::hook::Wakeable;
use co_watch::ring::RingState;

use crate::ring::{conversation, member};

use super::{Bench, CONVERSATION, Machine, NEWER, PEER, id, keyed, resumed};

/// A record whose process is gone names no conversation: the wake resumes the one the ringer keeps.
#[test]
fn a_wake_resumes_the_kept_conversation_not_a_dead_record_s() {
    let bench = Bench::peer();
    bench.machine.left(PEER, NEWER);
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    bench.tick(&ringer);
    assert_eq!(bench.launched(), [(CONVERSATION.into(), vec![id("M-200001")])]);
}

/// A member whose conversation nothing names is woken by nobody, and named stranded once.
#[test]
fn a_member_with_no_known_conversation_is_not_woken_and_named_once() {
    let bench = Bench::peer();
    bench.starts_from(&RingState::default());
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let tick = bench.claims(&ringer);
    assert_eq!(tick.wakes, []);
    assert_eq!(tick.stranded, [(member_name("peer"), "no conversation of it is known")]);
    bench.mail.owes("peer", &[("M-200001", false), ("M-200002", false)]);
    assert_eq!(bench.claims(&ringer).stranded, [], "named once per ringer");
    assert_eq!(bench.launched(), []);
}

/// A claude with no host id that runs the member's kept conversation, such as a wake another ringer started, is a live
/// session of the member.
#[test]
fn a_headless_claude_in_the_resumed_conversation_is_a_live_session() {
    let bench = Bench::peer();
    bench.machine.runs(88, None, CONVERSATION);
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(bench.tick(&ringer), []);
    assert_eq!(bench.launched(), []);
}

/// A member whose conversation is not known is stranded until a live session of it runs, and once
/// that session ends it is woken in the conversation the session ran.
#[test]
fn a_member_whose_conversation_is_not_known_is_woken_in_the_conversation_its_live_session_ran() {
    let bench = Bench::peer();
    bench.starts_from(&RingState::default());
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let stranded = [(member_name("peer"), "no conversation of it is known")];
    assert_eq!(bench.claims(&ringer).stranded, stranded);
    bench.machine.runs(77, Some(PEER), NEWER);
    assert_eq!(bench.tick(&ringer), [], "rung while it runs");
    assert_eq!(bench.ring().resumed[&member(PEER)], conversation(NEWER));
    bench.machine.running.lock().unwrap().remove(&77);
    bench.mail.owes("peer", &[("M-200001", false), ("M-200002", false)]);
    assert_eq!(bench.tick(&ringer).len(), 1);
    assert_eq!(bench.launched(), [(NEWER.into(), vec![id("M-200001"), id("M-200002")])]);
}

/// A member of a plain terminal, whose id is its conversation's, is woken in it once the terminal closed; a terminal of
/// no member is not kept.
#[test]
fn a_member_of_a_terminal_is_woken_in_its_conversation() {
    let bench = keyed(&[("peer", NEWER)]);
    let ringer = bench.ringer();
    bench.machine.runs(77, None, NEWER);
    bench.machine.runs(78, None, CONVERSATION);
    assert_eq!(bench.tick(&ringer), []);
    bench.machine.running.lock().unwrap().remove(&77);
    bench.mail.owes_as("peer", NEWER, &[("M-200001", false)]);
    bench.tick(&ringer);
    assert_eq!(bench.launched(), [(NEWER.into(), vec![id("M-200001")])]);
    assert!(!bench.ring().resumed.contains_key(&member(CONVERSATION)));
}

/// A wake that continued in another conversation than the one it resumed leaves that one as its member's last:
/// the next wake resumes it, a ringer started since included.
#[test]
fn a_wake_that_printed_another_conversation_is_followed_by_a_wake_in_that_one() {
    let bench = Bench::peer();
    bench
        .launch
        .ends
        .lock()
        .unwrap()
        .push_back(Ok(Some(conversation(NEWER))));
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(bench.tick(&ringer).len(), 1);
    assert_eq!(bench.ring().resumed[&member(PEER)], conversation(NEWER));
    bench.mail.owes("peer", &[("M-200001", false), ("M-200002", false)]);
    assert_eq!(
        bench.tick(&bench.ringer()).len(),
        1,
        "a ringer started since wakes it too"
    );
    assert_eq!(
        bench.launched(),
        [
            (CONVERSATION.into(), vec![id("M-200001")]),
            (NEWER.into(), vec![id("M-200002")])
        ]
    );
}

/// `ring.json` alone names the conversation a member is woken in: another file beside it names none. Break: read the
/// conversations of a `woken.json` where `ring.json` names none.
#[test]
fn no_file_but_ring_json_names_a_member_s_conversation() {
    let bench = Bench::peer();
    bench.starts_from(&RingState::default());
    fs::write(
        bench.home().watcher().join("woken.json"),
        serde_json::to_vec(&resumed(&[PEER])).unwrap(),
    )
    .unwrap();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let stranded = [(member_name("peer"), "no conversation of it is known")];
    assert_eq!(bench.claims(&ringer).stranded, stranded);
    assert_eq!(bench.launched(), []);
}

/// Break: count a member as reached by the conversation kept for it alone, and one whose transcript is gone is; take
/// session records that do not read for none, and one whose session runs is not.
#[test]
fn a_member_is_reached_by_a_running_session_or_a_conversation_a_wake_can_resume() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let ringer = folder.path().join("ring.json");
    fs::write(&ringer, serde_json::to_vec(&resumed(&[PEER])).unwrap()).expect("the ringer's state");
    let reached = |machine: Machine, member: &str| {
        let wakeable = Wakeable {
            processes: Arc::new(machine),
            ringer: ringer.clone(),
        };
        let look = wakeable.look();
        look(member)
    };
    let removed = || Machine {
        removed: BTreeSet::from([CONVERSATION.to_owned()]),
        ..Machine::default()
    };
    assert!(reached(Machine::default(), PEER), "a wake resumes it");
    assert!(!reached(removed(), PEER), "its transcript is gone");
    let running = removed();
    running.runs(7, Some(PEER), NEWER);
    assert!(reached(running, PEER), "its session runs");
    let unread = removed();
    *unread.unlisted.lock().unwrap() = true;
    assert!(reached(unread, PEER), "whether its session runs is not known");
    let ended = removed();
    ended.left(PEER, NEWER);
    assert!(!reached(ended, PEER), "its session ended");
    assert!(
        !reached(Machine::default(), "local_other"),
        "no conversation of it is kept"
    );
}
