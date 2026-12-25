//! Who is rung, and who is woken, for the messages due to them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;

use co_fixtures::member_name;
use co_watch::ring::{Ran, Tick, WAKES_AT_ONCE, Wake};

use crate::ring::{conversation, member};

use super::{Bench, CONVERSATION, Doorbell, Machine, PEER, Roster, id, keyed, resumed};

/// `test_a_down_recipient_is_resumed_once_per_new_message_and_a_running_one_never`.
#[test]
fn a_down_member_is_woken_once_per_new_message_and_a_live_one_never() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let ran = bench.tick(&ringer);
    assert_eq!(
        ran,
        [(
            Wake {
                member: member(PEER),
                claude: conversation(CONVERSATION),
                cwd: format!("/work/{CONVERSATION}").into(),
                unread: vec![id("M-200001")],
            },
            Ran::Woke
        )]
    );
    assert_eq!(bench.tick(&ringer), [], "woken once for M-200001");
    bench.mail.owes("peer", &[("M-200001", false), ("M-200002", false)]);
    bench.tick(&ringer);
    assert_eq!(
        bench.launched(),
        [
            (CONVERSATION.into(), vec![id("M-200001")]),
            (CONVERSATION.into(), vec![id("M-200002")])
        ]
    );
    bench.machine.runs(77, Some(PEER), CONVERSATION);
    bench
        .mail
        .owes("peer", &[("M-200001", false), ("M-200002", false), ("M-200003", false)]);
    assert_eq!(bench.tick(&ringer), [], "a live session reads its own inbox");
    assert_eq!(
        *bench.doorbell.rung.lock().unwrap(),
        [PEER],
        "and is rung for what it was not rung for"
    );
    assert!(bench.ring().wakes.is_empty());
}

/// A ring counts as heard only once a later turn ends without the plan's limit: a live session idle after a turn the
/// limit ended keeps its rung messages unread when no newer message rings them
/// again. Another session's normal turn end rings it again once; with none, nothing does. A
/// session that is busy, or whose last turn ended well, is not rung again.
#[test]
fn a_session_its_plans_limit_stopped_is_rung_again_when_another_turn_ends() {
    let bench = Bench::peer();
    bench.machine.runs(77, Some(PEER), CONVERSATION);
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    bench.tick(&ringer);
    assert_eq!(*bench.doorbell.rung.lock().unwrap(), [PEER]);
    bench.machine.limited.lock().unwrap().insert(CONVERSATION.to_owned());

    bench.tick(&ringer);
    assert_eq!(
        bench.doorbell.rung.lock().unwrap().len(),
        1,
        "no turn ended since: nothing rings it"
    );

    ringer.serves();
    bench.tick(&ringer);
    assert_eq!(
        *bench.doorbell.rung.lock().unwrap(),
        [PEER, PEER],
        "another turn ended: rung again"
    );
    bench.tick(&ringer);
    assert_eq!(bench.doorbell.rung.lock().unwrap().len(), 2, "once per ended turn");

    bench.machine.records.lock().unwrap()[1].status = Some("busy".into());
    ringer.serves();
    bench.tick(&ringer);
    assert_eq!(
        bench.doorbell.rung.lock().unwrap().len(),
        2,
        "a busy session is in a turn"
    );

    bench.machine.records.lock().unwrap()[1].status = None;
    bench.machine.limited.lock().unwrap().clear();
    ringer.serves();
    bench.tick(&ringer);
    assert_eq!(
        bench.doorbell.rung.lock().unwrap().len(),
        2,
        "a turn that ended well heard its ring"
    );
}

/// A member whose wake runs is not claimed again for a message that arrives meanwhile: the running wake reads it.
#[test]
fn a_member_whose_wake_runs_is_not_claimed_again_for_a_new_message() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let first = bench.claims(&ringer);
    bench.mail.owes("peer", &[("M-200001", false), ("M-200002", false)]);
    assert_eq!(bench.claims(&ringer).wakes, []);
    assert_eq!(
        bench.ring().wakes[&member(PEER)].unread,
        [id("M-200001")],
        "the running wake's claim stands"
    );
    ringer.run(&first.wakes[0], &|| ()).unwrap();
    assert_eq!(
        bench.tick(&ringer)[0].0.unread,
        [id("M-200002")],
        "woken for it once that wake ended"
    );
}

/// Switch check: a message read with `co msg read` leaves `msg.due`, and is never rung or woken for again.
#[test]
fn a_message_read_is_never_rung_or_woken_for_again() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    bench.mail.owes("peer", &[]);
    assert_eq!(bench.tick(&ringer), []);
    bench.machine.runs(77, Some(PEER), CONVERSATION);
    bench.tick(&ringer);
    assert_eq!(bench.launched(), []);
    assert!(bench.doorbell.rung.lock().unwrap().is_empty());
}

/// Switch check: a daemon message to a down session wakes it within the tick that first reads it.
#[test]
fn a_daemon_message_to_a_down_session_wakes_it_within_one_tick() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    assert_eq!(bench.tick(&ringer), []);
    bench.mail.owes("peer", &[("M-200007", true)]);
    assert_eq!(bench.tick(&ringer).len(), 1);
    assert_eq!(bench.launched(), [(CONVERSATION.into(), vec![id("M-200007")])]);
}

/// A standing name another session took since: the messages kept under the first session wake that session's
/// conversation, never the new one's. Break: the ringer resolving the due's name in its own directory.
#[test]
fn a_name_another_session_took_wakes_the_session_its_messages_are_kept_under() {
    let bench = keyed(&[("peer", "local_new"), ("peer, before", PEER)]);
    let ringer = bench.ringer();
    bench.mail.owes_as("peer", PEER, &[("M-200001", false)]);
    let ran = bench.tick(&ringer);
    assert_eq!(
        ran.iter().map(|(wake, _)| wake.member.clone()).collect::<Vec<_>>(),
        [member(PEER)]
    );
    assert_eq!(bench.launched(), [(CONVERSATION.into(), vec![id("M-200001")])]);
}

/// A member renamed since the daemon labelled it: its messages still wake it. Break: the ringer resolving the due's
/// name, which names nobody now.
#[test]
fn a_renamed_member_is_woken_by_its_session() {
    let bench = keyed(&[("peer-2", PEER)]);
    let ringer = bench.ringer();
    bench.mail.owes_as("peer", PEER, &[("M-200001", false)]);
    bench.tick(&ringer);
    assert_eq!(bench.launched(), [(CONVERSATION.into(), vec![id("M-200001")])]);
}

/// A session the staff names no more is rung and woken by nobody, and named stranded, even while its name names
/// another member. Break: `is_member` answering yes.
#[test]
fn a_session_no_longer_on_the_staff_is_named_stranded() {
    let bench = keyed(&[("peer", "local_new")]);
    let ringer = bench.ringer();
    bench.mail.owes_as("peer", PEER, &[("M-200001", false)]);
    let tick = bench.claims(&ringer);
    assert_eq!(tick.wakes, []);
    assert_eq!(tick.stranded, [(member_name("peer"), "it has no session on the staff")]);
}

/// A member whose turn the app cut waits for `co cut`, not for a wake.
#[test]
fn a_member_whose_turn_the_app_cut_is_not_woken() {
    let staff = Roster {
        sessions: BTreeMap::from([("peer".into(), PEER.into())]),
        ..Roster::default()
    };
    let machine = Machine {
        cut: BTreeSet::from([PEER.to_owned()]),
        ..Machine::default()
    };
    let bench = Bench::new(staff, machine, Doorbell::default());
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(bench.tick(&ringer), []);
}

/// `test_a_restart_starts_no_wake_beyond_the_limit_and_the_longest_waiting_is_next`: at most WAKES_AT_ONCE wakes run,
/// the member whose oldest message waits longest first.
#[test]
fn no_more_wakes_run_than_the_limit_and_the_longest_waiting_is_first() {
    let names = ["a", "b", "c", "d", "e"];
    let staff = Roster {
        sessions: names.iter().map(|n| ((*n).to_owned(), format!("local_{n}"))).collect(),
        ..Roster::default()
    };
    let bench = Bench::new(staff, Machine::default(), Doorbell::default());
    bench.starts_from(&resumed(&["local_a", "local_b", "local_c", "local_d", "local_e"]));
    let ringer = bench.ringer();
    for (n, name) in names.iter().enumerate() {
        bench.mail.owes(name, &[(&format!("M-20000{}", 5 - n), false)]);
    }
    let tick = bench.claims(&ringer);
    let woken: Vec<&str> = tick.wakes.iter().map(|w| w.member.as_str()).collect();
    assert_eq!(woken.len(), WAKES_AT_ONCE);
    assert_eq!(woken, ["local_e", "local_d", "local_c", "local_b"]);
    assert_eq!(
        bench.claims(&ringer).wakes,
        [],
        "the next tick waits for a running one to end"
    );
    ringer.run(&tick.wakes[0], &|| ()).unwrap();
    let next: Vec<String> = bench
        .claims(&ringer)
        .wakes
        .iter()
        .map(|w| w.member.to_string())
        .collect();
    assert_eq!(next, ["local_a"]);
}

/// A member that is off is neither rung nor woken for the messages left with it, nor counted stranded.
///
/// Break: ring it like the rest, and its launcher starts a turn.
#[test]
fn a_member_that_is_off_is_neither_rung_nor_woken() {
    let staff = Roster {
        sessions: BTreeMap::from([("kimi".into(), "local_kimi".into()), ("peer".into(), PEER.into())]),
        launchers: BTreeSet::from(["local_kimi".to_owned()]),
        off: BTreeSet::from(["local_kimi".to_owned(), PEER.to_owned()]),
        ..Roster::default()
    };
    let bench = Bench::new(staff, Machine::default(), Doorbell::default());
    let ringer = bench.ringer();
    bench.mail.owes("kimi", &[("M-200001", true)]);
    bench.mail.owes("peer", &[("M-200002", true)]);
    let tick = bench.claims(&ringer);
    assert_eq!((tick.rung, tick.wakes.len(), tick.stranded.len()), (vec![], 0, 0));
}

/// `ring_launchers`: a member in another harness is rung, never woken, for the messages that summon it, once per new
/// set.
#[test]
fn a_launcher_is_rung_once_per_new_summons() {
    let staff = Roster::launcher();
    let bench = Bench::new(staff, Machine::default(), Doorbell::default());
    let ringer = bench.ringer();
    bench.mail.owes("kimi", &[("M-200001", false)]);
    assert_eq!(bench.claims(&ringer).rung, [], "an answer summons no launcher");
    bench.mail.owes("kimi", &[("M-200001", false), ("M-200002", true)]);
    assert_eq!(bench.claims(&ringer).rung, [member("local_kimi")]);
    assert_eq!(bench.claims(&ringer).rung, [], "rung once for M-200002");
    bench.mail.owes("kimi", &[("M-200002", true), ("M-200003", true)]);
    assert_eq!(
        bench.claims(&ringer).rung,
        [member("local_kimi")],
        "again for a new one"
    );
    assert_eq!(bench.launched(), []);
}

/// A ring nothing listens to is not counted: the next tick rings again.
#[test]
fn a_ring_nothing_heard_is_rung_again() {
    let staff = Roster::launcher();
    let doorbell = Doorbell {
        deaf: BTreeSet::from(["local_kimi".to_owned()]),
        ..Doorbell::default()
    };
    let bench = Bench::new(staff, Machine::default(), doorbell);
    let ringer = bench.ringer();
    bench.mail.owes("kimi", &[("M-200002", true)]);
    bench.claims(&ringer);
    bench.claims(&ringer);
    assert_eq!(bench.doorbell.rung.lock().unwrap().len(), 2);
}

/// One tick rings, wakes or names stranded every member due, each once, for a message imported into the daemon's log
/// too. Break: leave one member out of the tick.
#[test]
fn one_tick_serves_every_member_due() {
    let staff = Roster {
        sessions: BTreeMap::from([("peer".into(), PEER.into()), ("kimi".into(), "local_kimi".into())]),
        launchers: BTreeSet::from(["local_kimi".to_owned()]),
        ..Roster::default()
    };
    let machine = Machine::default();
    machine.left(PEER, CONVERSATION);
    let bench = Bench::new(staff, machine, Doorbell::default());
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-70131", false)]);
    bench.mail.owes("kimi", &[("M-200002", true)]);
    bench.mail.owes("arch-2", &[("M-200003", false)]);
    let tick = bench.claims(&ringer);
    assert_eq!(tick.rung, [member("local_kimi")]);
    assert_eq!(
        tick.wakes.iter().map(|wake| &wake.member).collect::<Vec<_>>(),
        [&member(PEER)]
    );
    assert_eq!(
        tick.stranded,
        [(member_name("arch-2"), "it has no session on the staff")]
    );
    assert_eq!(bench.claims(&ringer), Tick::default(), "each once");
}

/// A tick reads the staff once, and the cuts once a member it would wake is down, however
/// many members are due; at `*` a pass read them once per member, about half a second each on a store of thousands of messages.
#[test]
fn a_tick_reads_the_staff_once_and_the_cuts_once_whatever_its_due_members() {
    let names: Vec<String> = (1..=30).map(|n| format!("dev-{n}")).collect();
    let staff = Roster {
        sessions: names
            .iter()
            .map(|name| (name.clone(), format!("local_{name}")))
            .collect(),
        ..Roster::default()
    };
    let bench = Bench::new(staff, Machine::default(), Doorbell::default());
    let ringer = bench.ringer();
    assert_eq!(ringer.tick(Some(&[])).unwrap(), Tick::default());
    assert_eq!(bench.staff.reads.load(Ordering::SeqCst), 1);
    assert_eq!(
        bench.machine.cuts_read.load(Ordering::SeqCst),
        0,
        "no member down: no cuts read"
    );
    let ids: Vec<String> = (1..=30).map(|n| format!("M-{}", 200_000 + n)).collect();
    for (name, id) in names.iter().zip(&ids) {
        bench.mail.owes(name, &[(id.as_str(), false)]);
    }
    let tick = bench.claims(&ringer);
    assert_eq!(
        tick.stranded.len(),
        30,
        "each member down came past its cut to its conversation"
    );
    assert_eq!(bench.staff.reads.load(Ordering::SeqCst), 2);
    assert_eq!(bench.machine.cuts_read.load(Ordering::SeqCst), 1);
}

/// The messages a member was woken for are kept only while they are due to it, so `ring.json` does not grow
/// with every message ever woken for.
#[test]
fn a_message_no_longer_due_is_forgotten_as_woken() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false), ("M-200002", false)]);
    assert_eq!(bench.tick(&ringer).len(), 1);
    assert_eq!(bench.ring().woken[&member(PEER)], [id("M-200001"), id("M-200002")]);
    bench.mail.owes("peer", &[("M-200002", false)]);
    assert_eq!(bench.tick(&ringer), [], "woken for it already");
    assert_eq!(bench.ring().woken[&member(PEER)], [id("M-200002")]);
}

/// The messages a live member heard are kept as a set: the same ids again, reordered or fewer, ring
/// nothing, and one new id rings it again.
#[test]
fn a_live_member_is_rung_again_only_for_an_id_it_has_not_heard() {
    let bench = Bench::peer();
    bench.machine.runs(77, Some(PEER), CONVERSATION);
    let ringer = bench.ringer();
    bench
        .mail
        .owes("peer", &[("M-200001", false), ("M-200002", false), ("M-200003", false)]);
    bench.tick(&ringer);
    assert_eq!(*bench.doorbell.rung.lock().unwrap(), [PEER]);
    bench.mail.owes("peer", &[("M-200003", false), ("M-200001", false)]);
    bench.tick(&ringer);
    assert_eq!(
        bench.doorbell.rung.lock().unwrap().len(),
        1,
        "a reordered subset was heard"
    );
    bench
        .mail
        .owes("peer", &[("M-200003", false), ("M-200001", false), ("M-200004", false)]);
    bench.tick(&ringer);
    assert_eq!(*bench.doorbell.rung.lock().unwrap(), [PEER, PEER], "one new id");
}
