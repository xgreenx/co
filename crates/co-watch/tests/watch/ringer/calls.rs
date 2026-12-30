//! The call of a chat whose process ended: through which chat it goes, when it stands in for a headless wake, and what
//! follows when no call starts the chat.

use std::{
    collections::BTreeSet,
    sync::atomic::Ordering,
};

use co_messages::envelope::UncalledAsk;
use co_watch::ring::{
    RETRY,
    Ringer,
    WAKES_AT_ONCE,
    calls::{
        CALL_WAIT,
        CALLED_KEPT,
        CALLS,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use super::{
    Bench,
    CONVERSATION,
    Doorbell,
    Machine,
    NEWER,
    PEER,
    Roster,
    conversation,
    id,
    member,
    resumed,
};

/// A chat of the app that runs beside the one called.
const UP: &str = "local_up";
const ALSO_UP: &str = "local_also-up";

impl Bench {
    /// `peer`, whose chat last ran in [`CONVERSATION`] and has no process, with a message due, beside chats that run.
    fn chat_down(staff: Roster, doorbell: Doorbell, up: &[&str]) -> Bench {
        let machine = Machine::default();
        for (n, chat) in up.iter().enumerate() {
            machine.runs(80 + n as u32, Some(chat), NEWER);
        }
        let bench = Bench::new(staff, machine, doorbell);
        let mut state = resumed(&[PEER]);
        state.chats = state.resumed.clone();
        bench.starts_from(&state);
        bench.mail.owes("peer", &[("M-200001", false)]);
        bench
    }

    fn staff_of_peer() -> Roster {
        Roster {
            sessions: [("peer".into(), PEER.into())].into(),
            ..Roster::default()
        }
    }

    fn passes(&self, by: &str) -> (String, String) {
        (by.to_owned(), PEER.to_owned())
    }

    fn passed(&self) -> Vec<(String, String)> {
        self.doorbell.passed.lock().unwrap().clone()
    }

    fn later(&self, by: SignedDuration) {
        *self.hands.0.lock().unwrap() += by.as_secs();
    }

    /// Makes every call `peer`'s chat gets, none of which starts it.
    fn calls_in_vain(&self, ringer: &Ringer) {
        for call in 1..=CALLS {
            assert_eq!(self.tick(ringer), [], "call {call} stands in for the wake");
            assert_eq!(self.passed().len(), call);
            self.later(CALL_WAIT);
        }
    }
}

/// Breaks: launch the wake beside the call; call again before the chat had its time.
#[test]
fn a_chat_without_a_process_is_called_through_one_that_runs() {
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[UP]);
    let ringer = bench.ringer();
    assert_eq!(bench.tick(&ringer), []);
    assert_eq!(bench.tick(&ringer), [], "it has its time to start");
    assert_eq!(bench.passed(), [bench.passes(UP)]);
    let over = Timestamp::from(Bench::now()) + CALL_WAIT;
    assert_eq!(ringer.next(), Some(over), "the loop looks again then");

    bench.machine.runs(77, Some(PEER), CONVERSATION);
    bench.later(CALL_WAIT);
    assert_eq!(bench.tick(&ringer), []);
    assert_eq!(bench.passed().len(), 1, "it runs");
    assert!(bench.ring().called.is_empty());
}

/// Breaks: go on calling; wake nobody after the last call; tell the managers at each tick.
#[test]
fn after_three_calls_in_vain_the_managers_hear_it_and_the_wake_runs() {
    let up = [UP, ALSO_UP];
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &up);
    let ringer = bench.ringer();
    bench.calls_in_vain(&ringer);
    assert_eq!(
        bench.passed(),
        [ALSO_UP, UP, ALSO_UP].map(|by| bench.passes(by)),
        "each through another"
    );
    assert_eq!(*bench.notices.uncalled.lock().unwrap(), []);

    assert_eq!(bench.tick(&ringer).len(), 1, "woken headless");
    bench.mail.owes("peer", &[("M-200002", false)]);
    assert_eq!(bench.tick(&ringer).len(), 1);
    assert_eq!(bench.passed().len(), CALLS);
    let told = UncalledAsk {
        member: member(PEER),
    };
    assert_eq!(*bench.notices.uncalled.lock().unwrap(), [told]);
}

/// Break: count the managers as told although the daemon refused.
#[test]
fn a_word_to_the_managers_that_the_daemon_refused_is_asked_again() {
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[UP]);
    let ringer = bench.ringer();
    bench.calls_in_vain(&ringer);
    bench.notices.refuses.store(true, Ordering::SeqCst);
    bench.tick(&ringer);
    bench.notices.refuses.store(false, Ordering::SeqCst);
    bench.tick(&ringer);
    bench.tick(&ringer);
    assert_eq!(bench.notices.uncalled.lock().unwrap().len(), 2);
}

/// Break: keep the calls for good.
#[test]
fn a_chat_that_did_not_start_is_called_anew_a_day_later() {
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[UP]);
    let ringer = bench.ringer();
    bench.calls_in_vain(&ringer);
    bench.tick(&ringer);
    bench.later(CALLED_KEPT);
    bench.mail.owes("peer", &[("M-200002", false)]);
    assert_eq!(bench.tick(&ringer), []);
    assert_eq!(bench.passed().len(), CALLS + 1);
}

/// Break: take a chat that does not listen for one that took the call.
#[test]
fn a_call_goes_to_the_next_chat_where_the_first_does_not_listen() {
    let deaf = Doorbell {
        deaf: BTreeSet::from([ALSO_UP.to_owned()]),
        ..Doorbell::default()
    };
    let bench = Bench::chat_down(Bench::staff_of_peer(), deaf, &[UP, ALSO_UP]);
    assert_eq!(bench.tick(&bench.ringer()), []);
    assert_eq!(bench.passed(), [ALSO_UP, UP].map(|by| bench.passes(by)));
}

/// Break: count a call that no chat took.
#[test]
fn with_no_chat_to_pass_the_call_on_the_member_is_woken_headless() {
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[]);
    assert_eq!(bench.tick(&bench.ringer()).len(), 1);
    assert!(bench.ring().called.is_empty());
}

/// Break: call a chat whatever conversation it holds.
#[test]
fn a_chat_that_holds_another_conversation_than_the_member_s_is_not_called() {
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[UP]);
    let mut state = bench.ring();
    state.chats.insert(member(PEER), conversation(NEWER));
    bench.starts_from(&state);
    assert_eq!(bench.tick(&bench.ringer()).len(), 1);
    assert_eq!(bench.passed(), []);
}

/// Break: call the chat, whose first turn would read the whole conversation it is about to leave.
#[test]
fn a_member_that_begins_an_empty_conversation_is_not_called() {
    let staff = Roster {
        awaiting: BTreeSet::from([PEER.to_owned()]),
        ..Bench::staff_of_peer()
    };
    let bench = Bench::chat_down(staff, Doorbell::default(), &[UP]);
    assert_eq!(bench.tick(&bench.ringer()).len(), 1);
    assert_eq!(bench.passed(), []);
}

/// Breaks: note a headless wake's conversation as the chat's; note none of a chat that runs.
#[test]
fn a_chat_s_conversation_is_the_one_its_own_process_ran() {
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[]);
    let ringer = bench.ringer();
    let machine = bench.machine.clone();
    *bench.launch.pid.lock().unwrap() = Some(90);
    let runs = move || machine.runs(90, Some(PEER), NEWER);
    *bench.launch.meanwhile.lock().unwrap() = Some(Box::new(runs));
    let tick = ringer.tick(bench.mail.due().as_ref()).unwrap();
    // The wake's claude runs in another conversation while a tick passes.
    bench.machine.runs(90, Some(PEER), NEWER);
    ringer.tick(bench.mail.due().as_ref()).unwrap();
    assert_eq!(tick.wakes.len(), 1);
    let chats = |bench: &Bench| bench.ring().chats.get(&member(PEER)).cloned();
    assert_eq!(chats(&bench), Some(conversation(CONVERSATION)));

    ringer.run(&tick.wakes[0], &|| ()).unwrap();
    ringer.tick(bench.mail.due().as_ref()).unwrap();
    assert_eq!(chats(&bench), Some(conversation(NEWER)), "its own process");
}

/// Break: count the wakes alone.
#[test]
fn chats_that_are_starting_count_among_the_wakes_that_run_at_once() {
    let names: Vec<String> = (0..=WAKES_AT_ONCE).map(|n| format!("m{n}")).collect();
    let sessions: Vec<String> =
        names.iter().map(|name| format!("local_{name}")).collect();
    let staff = Roster {
        sessions: names.iter().cloned().zip(sessions.clone()).collect(),
        ..Roster::default()
    };
    let bench = Bench::chat_down(staff, Doorbell::default(), &[UP]);
    let sessions: Vec<&str> = sessions.iter().map(String::as_str).collect();
    let mut state = resumed(&sessions);
    state.chats = state.resumed.clone();
    bench.starts_from(&state);
    bench.mail.owes("peer", &[]);
    for (n, name) in names.iter().enumerate() {
        bench.mail.owes(name, &[(&format!("M-20001{n}"), false)]);
    }
    let ringer = bench.ringer();
    assert_eq!(bench.tick(&ringer), []);
    assert_eq!(bench.passed().len(), WAKES_AT_ONCE);
}

/// Break: call a chat again right after its member's wake failed.
#[test]
fn a_failed_wake_after_the_calls_waits_as_any_other() {
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[UP]);
    let ringer = bench.ringer();
    bench.calls_in_vain(&ringer);
    let failed = Err(co_watch::ring::WakeEnd::Failed("no claude".into()));
    bench.launch.ends.lock().unwrap().push_back(failed);
    assert_eq!(bench.tick(&ringer).len(), 1);
    assert_eq!(bench.tick(&ringer), []);
    bench.later(RETRY);
    let ran = bench.tick(&ringer);
    assert_eq!(ran[0].0.unread, [id("M-200001")]);
    assert_eq!(bench.passed().len(), CALLS);
}
