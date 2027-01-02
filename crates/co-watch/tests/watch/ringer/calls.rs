//! The call of a chat whose process ended: through which chat it goes, when it stands in for a headless wake, and what
//! follows when no call starts the chat.

use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::Ordering,
    },
};

use co_messages::msg::notices::{
    UncalledChat,
    Unstarted,
};
use co_watch::ring::{
    RETRY,
    RingState,
    Ringer,
    WAKES_AT_ONCE,
    WakeEnd,
    calls::{
        CALL_WAIT,
        CALLED_KEPT,
        CALLS,
        Called,
        Heard,
        LAST_CALL_WAIT,
        Lost,
        Passer,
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
/// A chat of the app that is no member's.
const PRIVATE: &str = "local_private";
/// The conversation of a chat that a person types in.
const TYPED_IN: &str = "33333333-3333-4333-8333-333333333333";

/// Why no call starts a chat where one was lost through each of `processes`.
fn unheard(processes: usize, write_in: &str) -> Unstarted {
    Unstarted::Unheard {
        processes,
        write_in: member(write_in),
    }
}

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
        state.asks = true;
        bench.starts_from(&state);
        bench.mail.owes("peer", &[("M-200001", false)]);
        bench
    }

    /// `peer` and two members whose chats can pass a call on.
    fn staff_of_peer() -> Roster {
        let sessions = [("peer", PEER), ("up", UP), ("also-up", ALSO_UP)];
        Roster {
            sessions: sessions.map(|(name, one)| (name.into(), one.into())).into(),
            ..Roster::default()
        }
    }

    fn passes(&self, by: &str) -> (String, String) {
        (by.to_owned(), PEER.to_owned())
    }

    fn passed(&self) -> Vec<(String, String)> {
        self.doorbell.passed.lock().unwrap().clone()
    }

    /// Why the managers were told that the chat does not start, each time.
    fn told_why(&self) -> Vec<Option<Unstarted>> {
        let told = self.notices.uncalled.lock().unwrap();
        told.iter().map(|ask| ask.why.clone()).collect()
    }

    /// A person typed in [`TYPED_IN`] so long after the bench started.
    fn types(&self, after: SignedDuration) {
        let at = Timestamp::from(Bench::now()) + after;
        let mut typed = self.machine.typed.lock().unwrap();
        typed.insert(TYPED_IN.to_owned(), at);
    }

    fn later(&self, by: SignedDuration) {
        *self.hands.0.lock().unwrap() += by.as_secs();
    }

    /// Makes every call `peer`'s chat gets, none of which starts it, with a tick at each time that [`Ringer::next`] names.
    fn calls_in_vain(&self, ringer: &Ringer) {
        for call in 1..=CALLS {
            assert_eq!(self.tick(ringer), [], "call {call} stands in for the wake");
            assert_eq!(self.passed().len(), call);
            self.later(CALL_WAIT);
        }
        assert_eq!(self.tick(ringer), [], "the last call has longer");
        self.later(LAST_CALL_WAIT - CALL_WAIT);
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
    let told = UncalledChat {
        member: member(PEER),
        since: Some(Bench::now()),
        why: Some(unheard(2, UP)),
        beside: Vec::new(),
    };
    assert_eq!(*bench.notices.uncalled.lock().unwrap(), [told]);
}

/// Breaks: leave the calls counted once the conversation that the chat opens lies there again; or give them back only after a
/// wake that ended well.
#[test]
fn a_chat_whose_history_was_gone_is_called_again_once_a_wake_began_it_anew() {
    let ends = [
        None,
        Some(WakeEnd::Failed("the plan's limit".into())),
        Some(WakeEnd::Cut("no result".into())),
    ];
    for end in ends {
        let mut bench =
            Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[UP]);
        let ringer = bench.ringer();
        bench.calls_in_vain(&ringer);
        drop(ringer);
        let machine = Arc::get_mut(&mut bench.machine).unwrap();
        machine.removed = BTreeSet::from([CONVERSATION.to_owned()]);
        let staff = Arc::get_mut(&mut bench.staff).unwrap();
        staff.folders.insert(PEER.into(), "/work/own".into());
        let ended = end.clone().map(Err);
        bench.launch.ends.lock().unwrap().extend(ended);
        let ringer = bench.ringer();
        let ran = bench.tick(&ringer);
        assert!(ran[0].0.empty, "{ran:?}");
        let why = Unstarted::Gone {
            opens: conversation(CONVERSATION),
        };
        assert_eq!(bench.told_why(), [Some(why)]);
        drop(ringer);

        Arc::get_mut(&mut bench.machine).unwrap().removed.clear();
        bench.mail.owes("peer", &[("M-200002", false)]);
        bench.later(RETRY);
        assert_eq!(
            bench.tick(&bench.ringer()),
            [],
            "{end:?}: the chat is called"
        );
        assert_eq!(bench.passed().len(), CALLS + 1, "{end:?}");
    }
}

/// Breaks: call through the chat last at work whatever became of its calls; keep it last once its process began anew; or forget
/// what was lost as the ringer starts again.
#[test]
fn a_chat_whose_call_started_nothing_is_asked_last_until_its_process_begins_anew() {
    let up = [UP, ALSO_UP];
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &up);
    let ringer = bench.ringer();
    bench.tick(&ringer);
    bench.later(CALL_WAIT);
    bench.tick(&ringer);
    assert_eq!(bench.passed(), [ALSO_UP, UP].map(|by| bench.passes(by)));

    let comes_and_goes = |ringer: &Ringer| {
        bench.machine.runs(77, Some(PEER), CONVERSATION);
        bench.tick(ringer);
        bench.machine.running.lock().unwrap().remove(&77);
    };
    comes_and_goes(&ringer);
    drop(ringer);
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200002", false)]);
    bench.tick(&ringer);
    assert_eq!(
        bench.passed()[2..],
        [bench.passes(UP)],
        "the other was last at work"
    );

    comes_and_goes(&ringer);
    bench.machine.running.lock().unwrap().remove(&81);
    bench.machine.runs(82, Some(ALSO_UP), NEWER);
    bench.tick(&ringer);
    assert_eq!(bench.ring().lost, [], "it runs anew");
}

/// Break: ask the one last at work, of which nobody knows whether the app hears it.
#[test]
fn a_chat_whose_call_started_one_is_asked_before_those_not_tried_yet() {
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[UP]);
    let ringer = bench.ringer();
    bench.tick(&ringer);
    bench.machine.runs(77, Some(PEER), CONVERSATION);
    bench.tick(&ringer);
    bench.machine.running.lock().unwrap().remove(&77);
    drop(ringer);

    bench.machine.runs(81, Some(ALSO_UP), NEWER);
    bench.mail.owes("peer", &[("M-200002", false)]);
    bench.tick(&bench.ringer());
    assert_eq!(bench.passed(), [UP, UP].map(|by| bench.passes(by)));
}

/// Break: count the last call as lost before all of its time is over.
#[test]
fn a_chat_that_started_one_again_is_asked_first_again() {
    let up = [UP, ALSO_UP];
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &up);
    let ringer = bench.ringer();
    bench.calls_in_vain(&ringer);
    // The third call went through the one last at work once more.
    bench.machine.runs(77, Some(PEER), CONVERSATION);
    bench.tick(&ringer);
    bench.machine.running.lock().unwrap().remove(&77);
    bench.mail.owes("peer", &[("M-200002", false)]);
    bench.tick(&ringer);
    assert_eq!(bench.passed()[CALLS..], [bench.passes(ALSO_UP)]);
}

/// Breaks: call three times through chats that all lost one; ask the one last at work each time; or forget the order as the
/// ringer starts again.
#[test]
fn once_calls_were_lost_through_every_chat_one_is_asked_once_and_each_in_turn() {
    let up = [UP, ALSO_UP];
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &up);
    let ringer = bench.ringer();
    bench.calls_in_vain(&ringer);
    bench.tick(&ringer);
    drop(ringer);

    for (n, by) in [UP, ALSO_UP, UP].into_iter().enumerate() {
        let ringer = bench.ringer();
        bench.machine.runs(77, Some(PEER), CONVERSATION);
        bench.tick(&ringer);
        bench.machine.running.lock().unwrap().remove(&77);
        bench.mail.owes("peer", &[(&format!("M-20001{n}"), false)]);
        assert_eq!(bench.tick(&ringer), []);
        bench.later(CALL_WAIT);
        assert_eq!(bench.tick(&ringer), [], "it may start late");
        assert_eq!(bench.passed()[CALLS + n..], [bench.passes(by)]);
        bench.later(LAST_CALL_WAIT - CALL_WAIT);
        assert_eq!(bench.tick(&ringer).len(), 1, "woken headless");
    }
}

/// Breaks: give a chat no call back once the app hears one; take what was typed before a lost call for a sign; look for it
/// only before a call; or give a chat that does not start its calls back without end.
#[test]
fn a_chat_is_called_again_through_one_that_a_person_typed_in_since() {
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[ALSO_UP]);
    bench.machine.runs(70, Some(UP), TYPED_IN);
    bench.types(SignedDuration::from_secs(-1));
    let ringer = bench.ringer();
    bench.calls_in_vain(&ringer);
    bench.tick(&ringer);
    assert_eq!(bench.told_why(), [Some(unheard(2, UP))]);

    bench.mail.owes("peer", &[("M-200002", false)]);
    assert_eq!(bench.tick(&ringer).len(), 1, "nobody typed since");
    bench.types(SignedDuration::from_hours(1));
    bench.later(SignedDuration::from_hours(2));
    drop(ringer);
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200003", false)]);
    assert_eq!(bench.tick(&ringer), []);
    assert_eq!(bench.passed()[CALLS..], [bench.passes(UP)]);

    for _ in 1..CALLS {
        bench.later(CALL_WAIT);
        assert_eq!(bench.tick(&ringer), [], "it has all its calls");
    }
    bench.later(LAST_CALL_WAIT);
    // Typed since the last call through it: the notice no longer says that none is heard.
    bench.types(SignedDuration::from_hours(3));
    assert_eq!(bench.tick(&ringer).len(), 1);
    assert_eq!(bench.told_why()[1..], [None]);
    bench.mail.owes("peer", &[("M-200004", false)]);
    assert_eq!(bench.tick(&ringer).len(), 1, "back once");
    assert_eq!(bench.passed().len(), 2 * CALLS);
}

/// Break: look for a person's prompt only in the chats through which a call was lost, or only since that.
#[test]
fn a_chat_that_a_person_typed_in_is_asked_though_no_call_went_through_it() {
    let mut staff = Bench::staff_of_peer();
    staff.sessions.insert("third".into(), "local_third".into());
    let up = [ALSO_UP, "local_third"];
    let bench = Bench::chat_down(staff, Doorbell::default(), &up);
    bench.machine.runs(70, Some(UP), TYPED_IN);
    let by = Passer {
        chat: member("local_third"),
        pid: 81,
    };
    let mut state = bench.ring();
    let at = Bench::now();
    state.heard = Some(Heard { by, at });
    bench.starts_from(&state);
    bench.types(SignedDuration::from_secs(10));
    bench.later(SignedDuration::from_mins(1));
    let ringer = bench.ringer();
    bench.tick(&ringer);
    bench.later(CALL_WAIT);
    bench.tick(&ringer);
    assert_eq!(
        bench.passed(),
        ["local_third", UP].map(|by| bench.passes(by)),
        "the one last at work was not typed in"
    );
}

/// Break: keep one for heard that takes no call, and look for no other.
#[test]
fn a_heard_chat_that_does_not_listen_is_known_as_heard_no_longer() {
    let deaf = Doorbell {
        deaf: BTreeSet::from([ALSO_UP.to_owned()]),
        ..Doorbell::default()
    };
    let bench = Bench::chat_down(Bench::staff_of_peer(), deaf, &[UP, ALSO_UP]);
    let by = Passer {
        chat: member(ALSO_UP),
        pid: 81,
    };
    let mut state = bench.ring();
    let at = Bench::now();
    state.heard = Some(Heard { by: by.clone(), at });
    bench.starts_from(&state);
    bench.tick(&bench.ringer());
    assert_eq!(bench.ring().lost, [Lost { by, at: Some(at) }]);
}

/// Break: ask the same one for each chat that is closed while the call before it is still out.
#[test]
fn chats_closed_at_once_are_called_through_different_ones_where_all_lost_a_call() {
    let mut staff = Bench::staff_of_peer();
    staff.sessions.insert("other".into(), "local_other".into());
    let bench = Bench::chat_down(staff, Doorbell::default(), &[UP, ALSO_UP]);
    let mut state = resumed(&[PEER, "local_other"]);
    state.chats = state.resumed.clone();
    state.asks = true;
    state.lost = [(UP, 80), (ALSO_UP, 81)]
        .map(|(chat, pid)| Lost {
            by: Passer {
                chat: member(chat),
                pid,
            },
            at: Some(Bench::now()),
        })
        .into();
    bench.starts_from(&state);
    bench.mail.owes("other", &[("M-200002", false)]);
    bench.tick(&bench.ringer());
    let by: Vec<String> = bench.passed().into_iter().map(|(by, _)| by).collect();
    assert_eq!(by, [UP, ALSO_UP]);
    let called = bench.ring().called;
    assert!(
        called
            .values()
            .all(|called| called.tries == 1 && called.only)
    );
}

/// Break: drop the processes that a state saved without the time of their calls holds, or refuse to read it.
#[test]
fn a_state_without_the_time_of_a_lost_call_reads() {
    let saved = r#"{"lost": [{"chat": "local_up", "pid": 80}]}"#;
    let state: RingState = serde_json::from_str(saved).unwrap();
    assert!(!state.asks, "its ringer asked no chat");
    let by = Passer {
        chat: member(UP),
        pid: 80,
    };
    assert_eq!(state.lost, [Lost { by, at: None }]);
}

/// Breaks: wake the member as soon as the next call would be due; or tell the managers then.
#[test]
fn a_chat_has_three_minutes_from_its_first_call_before_its_member_is_woken_headless() {
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[UP]);
    let ringer = bench.ringer();
    for _ in 0..CALLS {
        assert_eq!(bench.tick(&ringer), []);
        bench.later(CALL_WAIT);
    }
    assert_eq!(bench.tick(&ringer), [], "it may start late");
    assert_eq!(bench.told_why(), []);
    let over = Timestamp::from(Bench::now()) + SignedDuration::from_mins(3);
    assert_eq!(ringer.next(), Some(over));

    bench.later(LAST_CALL_WAIT - CALL_WAIT);
    assert_eq!(bench.tick(&ringer).len(), 1);
    assert_eq!(bench.told_why(), [Some(unheard(1, UP))]);
}

/// Breaks: count a chat among the wakes that run for all the time after its last call; or look again only at the end of that.
#[test]
fn a_chat_called_for_the_last_time_keeps_others_waiting_no_longer_than_any_call() {
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[UP]);
    let last = Called {
        at: Bench::now(),
        tries: CALLS,
        only: false,
        again: false,
        by: None,
        told: false,
    };
    let mut state = bench.ring();
    state.called = (0..WAKES_AT_ONCE)
        .map(|n| (member(&format!("local_m{n}")), last.clone()))
        .collect();
    bench.starts_from(&state);
    let ringer = bench.ringer();
    assert_eq!(bench.tick(&ringer), []);
    assert_eq!(bench.passed(), [], "as many start as may");
    let over = Timestamp::from(Bench::now()) + CALL_WAIT;
    assert_eq!(ringer.next(), Some(over));

    bench.later(CALL_WAIT);
    assert_eq!(bench.tick(&ringer), []);
    assert_eq!(bench.passed(), [bench.passes(UP)]);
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
    assert_eq!(bench.passed(), [bench.passes(UP)]);
}

/// Breaks: call through a chat that passes nothing on; count such a call; ask it again at each message; tell the managers
/// nothing, or at each wake; or take a person's prompt there for a sign that calls go through.
#[test]
fn where_no_chat_passes_a_call_on_none_is_spent_and_the_managers_hear_what_mends_it() {
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[ALSO_UP]);
    bench.machine.runs(70, Some(UP), TYPED_IN);
    let silent = BTreeSet::from([UP, ALSO_UP].map(str::to_owned));
    *bench.doorbell.silent.lock().unwrap() = silent;
    let ringer = bench.ringer();
    for id in ["M-200001", "M-200002"] {
        bench.mail.owes("peer", &[(id, false)]);
        assert_eq!(bench.tick(&ringer).len(), 1, "woken headless at once");
    }
    let asked = || bench.doorbell.asked.lock().unwrap().len();
    assert_eq!(asked(), 2, "each once");
    let why = Unstarted::Silent {
        processes: 2,
        reload_in: member(ALSO_UP),
    };
    assert_eq!(bench.told_why(), [Some(why)], "once");

    bench.types(SignedDuration::from_secs(10));
    bench.later(SignedDuration::from_mins(1));
    bench.mail.owes("peer", &[("M-200003", false)]);
    assert_eq!(bench.tick(&ringer).len(), 1, "typed in, and as silent");
    assert_eq!(asked(), 3);
    let state = bench.ring();
    assert!(state.called.is_empty() && state.heard.is_none());
    assert_eq!(bench.passed(), []);
    assert_eq!(bench.told_why().len(), 1);

    bench.doorbell.silent.lock().unwrap().remove(UP);
    bench.types(SignedDuration::from_mins(2));
    bench.later(SignedDuration::from_mins(3));
    drop(ringer);
    bench.mail.owes("peer", &[("M-200004", false)]);
    assert_eq!(bench.tick(&bench.ringer()), [], "its mod was loaded anew");
    assert_eq!(bench.passed(), [bench.passes(UP)]);
}

/// Breaks: tell nobody why a chat is not called where one that runs gives no word beside the silent ones; name that one to load
/// the mod anew in; or read again what was typed before the last look.
#[test]
fn the_managers_hear_of_a_silent_chat_beside_one_that_gives_no_word() {
    let deaf = Doorbell {
        silent: BTreeSet::from([UP.to_owned()]).into(),
        deaf: BTreeSet::from([ALSO_UP.to_owned()]),
        ..Doorbell::default()
    };
    let bench = Bench::chat_down(Bench::staff_of_peer(), deaf, &[UP, ALSO_UP]);
    let ringer = bench.ringer();
    assert_eq!(bench.tick(&ringer).len(), 1);
    let why = Unstarted::Silent {
        processes: 1,
        reload_in: member(UP),
    };
    assert_eq!(bench.told_why(), [Some(why)]);

    bench.later(SignedDuration::from_hours(1));
    bench.mail.owes("peer", &[("M-200002", false)]);
    assert_eq!(bench.tick(&ringer).len(), 1);
    let looked = Timestamp::from(Bench::now()) + SignedDuration::from_hours(1);
    let silent = bench.ring().silent;
    assert_eq!(
        silent
            .iter()
            .map(|one| one.at.into())
            .collect::<Vec<Timestamp>>(),
        [looked]
    );
}

/// Breaks: tell the managers of each closed chat though one act mends all; leave one of them unnamed; or tell of one more that
/// closes while they know of the cause.
#[test]
fn one_notice_names_all_chats_that_nothing_calls() {
    let mut staff = Bench::staff_of_peer();
    for name in ["pal", "pip"] {
        staff.sessions.insert(name.into(), format!("local_{name}"));
    }
    let bench = Bench::chat_down(staff, Doorbell::default(), &[UP]);
    let mut state = resumed(&[PEER, "local_pal", "local_pip"]);
    (state.chats, state.asks) = (state.resumed.clone(), true);
    bench.starts_from(&state);
    let silent = BTreeSet::from([UP.to_owned()]);
    *bench.doorbell.silent.lock().unwrap() = silent;
    let ringer = bench.ringer();
    bench.mail.owes("pal", &[("M-200002", false)]);
    bench.tick(&ringer);
    bench.mail.owes("pip", &[("M-200003", false)]);
    bench.tick(&ringer);
    let told = bench.notices.uncalled.lock().unwrap();
    let [told] = &told[..] else {
        panic!("one notice: {told:?}")
    };
    assert!(matches!(told.why, Some(Unstarted::Silent { .. })));
    let named: BTreeSet<&str> = [&told.member]
        .into_iter()
        .chain(&told.beside)
        .map(|member| member.as_str())
        .collect();
    assert_eq!(named, [PEER, "local_pal"].into());
}

/// Break: give the calls back for one that was typed in last and passes none on, and lose them through the others.
#[test]
fn a_silent_chat_that_a_person_typed_in_gives_no_calls_back() {
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[ALSO_UP]);
    bench.machine.runs(70, Some(UP), TYPED_IN);
    let silent = BTreeSet::from([UP.to_owned()]);
    *bench.doorbell.silent.lock().unwrap() = silent;
    let ringer = bench.ringer();
    bench.calls_in_vain(&ringer);
    bench.tick(&ringer);
    assert_eq!(bench.told_why(), [Some(unheard(1, ALSO_UP))]);

    bench.types(SignedDuration::from_hours(1));
    bench.later(SignedDuration::from_hours(2));
    bench.mail.owes("peer", &[("M-200002", false)]);
    assert_eq!(bench.tick(&ringer).len(), 1);
    assert_eq!(bench.passed().len(), CALLS);
    assert!(!bench.ring().called[&member(PEER)].again);
}

/// Breaks: let what a ringer counted that did not ask first keep a chat from its calls, also where it had them back before;
/// give them back at each start; or forget that a chat was called just now.
#[test]
fn calls_counted_before_chats_were_asked_come_back_once() {
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[UP]);
    let mut state = bench.ring();
    let spent = Called {
        at: Bench::now(),
        tries: CALLS,
        only: true,
        again: true,
        by: None,
        told: true,
    };
    state.called.insert(member(PEER), spent);
    let by = Passer {
        chat: member(UP),
        pid: 80,
    };
    let at = Bench::now();
    state.heard = Some(Heard { by, at });
    state.asks = false;
    bench.starts_from(&state);
    let ringer = bench.ringer();
    assert_eq!(bench.tick(&ringer), [], "it may be starting");
    assert_eq!(bench.passed(), []);
    bench.later(CALL_WAIT);
    bench.calls_in_vain(&ringer);
    assert_eq!(bench.tick(&ringer).len(), 1);
    drop(ringer);

    bench.mail.owes("peer", &[("M-200002", false)]);
    assert_eq!(bench.tick(&bench.ringer()).len(), 1, "spent for good");
    assert_eq!(bench.passed().len(), CALLS);
}

/// Break: count a call that no chat took.
#[test]
fn with_no_chat_to_pass_the_call_on_the_member_is_woken_headless() {
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[]);
    assert_eq!(bench.tick(&bench.ringer()).len(), 1);
    assert!(bench.ring().called.is_empty());
}

/// Breaks: call a chat whatever conversation it holds; tell nobody of it, or at each wake; pass over one that was called once
/// before; or tell the moment of the wake for the one since which the chat is down.
#[test]
fn a_chat_that_holds_another_conversation_than_the_member_s_is_not_called() {
    let once = Called {
        at: Bench::now(),
        tries: 1,
        only: false,
        again: false,
        by: None,
        told: false,
    };
    for called in [None, Some(once)] {
        let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[UP]);
        let mut state = bench.ring();
        state.chats.insert(member(PEER), conversation(NEWER));
        let before = called.map(|called| (member(PEER), called));
        state.called.extend(before);
        bench.starts_from(&state);
        let ringer = bench.ringer();
        bench.mail.owes("peer", &[]);
        assert_eq!(bench.tick(&ringer), []);
        assert_eq!(bench.told_why(), [], "nothing woke it");

        bench.later(SignedDuration::from_hours(1));
        for id in ["M-200001", "M-200002"] {
            bench.mail.owes("peer", &[(id, false)]);
            assert_eq!(bench.tick(&ringer).len(), 1);
        }
        assert_eq!(bench.passed(), []);
        let told = UncalledChat {
            member: member(PEER),
            since: Some(Bench::now()),
            why: Some(Unstarted::Elsewhere {
                opens: conversation(NEWER),
                runs: conversation(CONVERSATION),
            }),
            beside: Vec::new(),
        };
        assert_eq!(*bench.notices.uncalled.lock().unwrap(), [told], "once");
    }
}

/// Break: tell the managers of calls in vain that nobody made, as the member begins another conversation than its chat's.
#[test]
fn a_member_that_only_begins_another_conversation_is_told_of_at_the_wake_after() {
    let mut bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[]);
    let staff = Arc::get_mut(&mut bench.staff).unwrap();
    staff.cleared.insert(PEER.into(), NEWER.into());
    let machine = Arc::get_mut(&mut bench.machine).unwrap();
    machine.removed = BTreeSet::from([NEWER.to_owned()]);
    let ringer = bench.ringer();
    assert!(bench.tick(&ringer)[0].0.empty);
    assert_eq!(bench.told_why(), []);
    drop(ringer);

    Arc::get_mut(&mut bench.machine).unwrap().removed.clear();
    bench.mail.owes("peer", &[("M-200002", false)]);
    assert_eq!(bench.tick(&bench.ringer()).len(), 1);
    let why = Unstarted::Elsewhere {
        opens: conversation(CONVERSATION),
        runs: conversation(NEWER),
    };
    assert_eq!(bench.told_why(), [Some(why)]);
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
    let mut staff = Bench::staff_of_peer();
    staff
        .sessions
        .extend(names.iter().cloned().zip(sessions.clone()));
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
    let failed = Err(WakeEnd::Failed("no claude".into()));
    bench.launch.ends.lock().unwrap().push_back(failed);
    assert_eq!(bench.tick(&ringer).len(), 1);
    assert_eq!(bench.tick(&ringer), []);
    bench.later(RETRY);
    let ran = bench.tick(&ringer);
    assert_eq!(ran[0].0.unread, [id("M-200001")]);
    assert_eq!(bench.passed().len(), CALLS);
}

/// Break: take the headless wake, which runs under the chat's id, for the chat.
#[test]
fn a_headless_wake_that_runs_leaves_the_calls_in_vain_counted() {
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[UP]);
    let ringer = bench.ringer();
    bench.calls_in_vain(&ringer);
    let tick = ringer.tick(bench.mail.due().as_ref()).unwrap();
    assert_eq!(tick.wakes.len(), 1);
    bench.machine.runs(90, Some(PEER), CONVERSATION);
    ringer.tick(bench.mail.due().as_ref()).unwrap();
    bench.machine.running.lock().unwrap().remove(&90);
    ringer.run(&tick.wakes[0], &|| ()).unwrap();

    bench.mail.owes("peer", &[("M-200002", false)]);
    assert_eq!(bench.tick(&ringer).len(), 1, "woken at once");
    assert_eq!(bench.passed().len(), CALLS, "called no more");
    assert_eq!(bench.notices.uncalled.lock().unwrap().len(), 1, "told once");
}

/// Break: pass the call on through any chat that runs.
#[test]
fn a_call_goes_through_no_chat_that_is_no_member_s() {
    let up = [UP, PRIVATE];
    let bench = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &up);
    assert_eq!(bench.tick(&bench.ringer()), []);
    assert_eq!(bench.passed(), [bench.passes(UP)]);

    let alone = Bench::chat_down(Bench::staff_of_peer(), Doorbell::default(), &[PRIVATE]);
    assert_eq!(alone.tick(&alone.ringer()).len(), 1, "woken headless");
    assert_eq!(alone.passed(), []);
}

/// Break: order the chats by their last work alone.
#[test]
fn a_call_goes_through_a_member_at_rest_or_off_last() {
    let away = BTreeSet::from([ALSO_UP.to_owned()]);
    let resting = Roster {
        resting: away.clone(),
        ..Bench::staff_of_peer()
    };
    let off = Roster {
        off: away,
        ..Bench::staff_of_peer()
    };
    for staff in [resting, off] {
        let bench = Bench::chat_down(staff, Doorbell::default(), &[UP, ALSO_UP]);
        assert_eq!(bench.tick(&bench.ringer()), []);
        assert_eq!(bench.passed(), [bench.passes(UP)]);
    }
}
