//! The ringer's notices through the daemon once a wake ended: Python's `hand_over` and `sized`.

use std::{
    collections::{
        BTreeMap,
        VecDeque,
    },
    sync::{
        atomic::Ordering,
        mpsc,
    },
    thread,
};

use co_core::At;
use co_messages::envelope::{
    HandoverAsk,
    MessageId,
    SizedAsk,
    UnwokenAsk,
    WOKEN_LIMIT,
};
use co_watch::ring::{
    OVER,
    RETRY,
    Ran,
    RingState,
    Ringer,
    WakeEnd,
};

use super::{
    Bench,
    COMPACTED_AT,
    CONVERSATION,
    Doorbell,
    Machine,
    PEER,
    Roster,
    conversation,
    id,
    launched_earlier,
    member,
    resumed,
};

/// Another member's session.
const OTHER: &str = "local_other";

impl Bench {
    /// The app resumes `local_peer`'s session while the next wake's claude runs.
    fn resumed_beside(&self) {
        let machine = self.machine.clone();
        *self.launch.meanwhile.lock().unwrap() =
            Some(Box::new(move || machine.runs(78, Some(PEER), CONVERSATION)));
    }

    /// The hand-over the daemon heard for a wake of `local_peer` for `woken`, whose claude started at `since`.
    fn handed(woken: Vec<MessageId>, since: At) -> HandoverAsk {
        HandoverAsk {
            member: member(PEER),
            woken,
            since,
        }
    }

    /// The managers' notice of a wake of `local_peer` that read `tokens`.
    fn sized(tokens: u64) -> SizedAsk {
        SizedAsk {
            member: member(PEER),
            tokens,
            limit: COMPACTED_AT,
        }
    }

    /// Owes `local_peer` `n` messages and runs the wake a tick claims for the newest.
    fn wake_for(&self, ringer: &Ringer, n: usize) -> Ran {
        let owed: Vec<String> =
            (1..=n).map(|i| format!("M-{:06}", 200_000 + i)).collect();
        let ids: Vec<(&str, bool)> = owed.iter().map(|i| (i.as_str(), false)).collect();
        self.mail.owes("peer", &ids);
        let mut ran = self.tick(ringer);
        assert_eq!(ran.len(), 1, "one wake for M-{:06}", 200_000 + n);
        ran.remove(0).1
    }
}

/// `test_a_wake_runs_to_its_end_when_the_app_resumes_its_session_and_is_then_handed_over`: the session the app
/// resumed while the wake ran is told, once the wake ended, which messages it was for and since when it ran.
#[test]
fn a_wake_the_app_resumed_a_session_beside_is_handed_over_once_it_ended() {
    let bench = Bench::peer();
    *bench.launch.pid.lock().unwrap() = Some(77);
    bench.resumed_beside();
    let ringer = bench.ringer();
    assert_eq!(
        bench.wake_for(&ringer, 1),
        Ran::Woke,
        "the wake runs to its end"
    );
    assert_eq!(
        *bench.notices.handovers.lock().unwrap(),
        [Bench::handed(vec![id("M-200001")], Bench::now())]
    );
}

/// `test_a_wake_that_failed_beside_the_apps_session_is_handed_over_too`.
#[test]
fn a_wake_that_failed_beside_a_live_session_is_handed_over_too() {
    let bench = Bench::peer();
    *bench.launch.pid.lock().unwrap() = Some(77);
    let failed = WakeEnd::Failed("claude exit 1".into());
    bench
        .launch
        .ends
        .lock()
        .unwrap()
        .push_back(Err(failed.clone()));
    bench.resumed_beside();
    let ringer = bench.ringer();
    assert_eq!(bench.wake_for(&ringer, 1), Ran::Ended(failed));
    assert_eq!(
        *bench.notices.handovers.lock().unwrap(),
        [Bench::handed(vec![id("M-200001")], Bench::now())]
    );
}

/// `test_a_wake_no_other_process_took_is_handed_to_nobody`.
#[test]
fn a_wake_no_session_ran_beside_is_handed_to_nobody() {
    let bench = Bench::peer();
    *bench.launch.pid.lock().unwrap() = Some(77);
    let ringer = bench.ringer();
    assert_eq!(bench.wake_for(&ringer, 1), Ran::Woke);
    assert_eq!(*bench.notices.handovers.lock().unwrap(), []);
}

/// A wake whose claude never started ran beside nothing: the session that came up meanwhile hears no hand-over, and
/// reads the wake's messages as its own unread.
#[test]
fn a_wake_whose_claude_never_started_is_handed_to_nobody() {
    let bench = Bench::peer();
    let failed = WakeEnd::Failed("cannot run claude: No such file or directory".into());
    bench
        .launch
        .ends
        .lock()
        .unwrap()
        .push_back(Err(failed.clone()));
    bench.resumed_beside();
    let ringer = bench.ringer();
    assert_eq!(bench.wake_for(&ringer, 1), Ran::Ended(failed));
    assert_eq!(*bench.notices.handovers.lock().unwrap(), []);
}

/// The daemon bounds one hand-over at [`WOKEN_LIMIT`] woken messages: a wake for more names its first ones.
#[test]
fn a_hand_over_names_at_most_the_limit_of_woken_messages() {
    let bench = Bench::peer();
    *bench.launch.pid.lock().unwrap() = Some(77);
    bench.resumed_beside();
    let ringer = bench.ringer();
    let n = WOKEN_LIMIT + 1;
    assert_eq!(bench.wake_for(&ringer, n), Ran::Woke);
    let first: Vec<MessageId> = (1..=WOKEN_LIMIT)
        .map(|i| id(&format!("M-{:06}", 200_000 + i)))
        .collect();
    assert_eq!(bench.launched()[0].1.len(), n);
    assert_eq!(
        *bench.notices.handovers.lock().unwrap(),
        [Bench::handed(first, Bench::now())]
    );
}

/// `test_a_session_the_app_resumed_beside_a_wake_is_handed_over_to_after_a_restart`: a wake an earlier ringer left,
/// whose claude ended while a session of its member runs, is handed over at this ringer's first tick, while its
/// record still stands, so a ringer that stops before it ends the record hands it over again.
#[test]
fn an_earlier_ringer_s_wake_that_ended_beside_a_live_session_is_handed_over_before_its_record_ends()
 {
    let bench = Bench::peer();
    bench.left(&launched_earlier());
    bench.machine.runs(78, Some(PEER), CONVERSATION);
    *bench.notices.peek.lock().unwrap() = Some(RingState::file(&bench.home()));
    bench.ringer().tick(None).unwrap();
    assert_eq!(
        *bench.notices.handovers.lock().unwrap(),
        [Bench::handed(vec![id("M-200001")], Bench::now())]
    );
    let seen = bench.notices.seen.lock().unwrap().clone().unwrap();
    assert!(
        seen.wakes.contains_key(&member(PEER)),
        "the record stood at the hand-over"
    );
    assert_eq!(bench.ring().wakes, BTreeMap::new(), "and ended after it");
}

/// `test_the_manager_hears_once_when_a_wake_s_context_passes_the_notice_and_again_only_after_it_fell`.
#[test]
fn the_managers_hear_once_when_a_wake_s_context_passes_the_notice_and_again_only_after_it_fell()
 {
    let bench = Bench::peer();
    let sizes = [
        90_000,
        COMPACTED_AT,
        COMPACTED_AT + 1,
        450_000,
        80_000,
        400_000,
    ]
    .map(Some);
    *bench.launch.sizes.lock().unwrap() = sizes.into_iter().chain([None]).collect();
    let ringer = bench.ringer();
    let told: Vec<usize> = (1..=7)
        .map(|n| {
            assert_eq!(bench.wake_for(&ringer, n), Ran::Woke);
            bench.notices.sized.lock().unwrap().len()
        })
        .collect();
    assert_eq!(
        told,
        [0, 0, 1, 1, 1, 2, 2],
        "past the window once, not again while it stays past, again after a wake back under"
    );
    assert_eq!(
        *bench.notices.sized.lock().unwrap(),
        [Bench::sized(COMPACTED_AT + 1), Bench::sized(400_000)]
    );
    assert_eq!(
        bench.ring().large,
        BTreeMap::from([(member(PEER), 400_000)])
    );
}

/// Python sizes a wake that printed the conversation it continued: one that printed none, or was cut, reads no
/// context.
#[test]
fn a_wake_that_printed_no_conversation_or_was_cut_is_not_sized() {
    let bench = Bench::peer();
    let cut = WakeEnd::Cut("claude was stopped".into());
    *bench.launch.ends.lock().unwrap() = VecDeque::from([Ok(None), Err(cut.clone())]);
    *bench.launch.sizes.lock().unwrap() = VecDeque::from([Some(400_000), Some(400_000)]);
    let ringer = bench.ringer();
    assert_eq!(bench.wake_for(&ringer, 1), Ran::Woke);
    assert_eq!(bench.wake_for(&ringer, 2), Ran::Ended(cut));
    assert_eq!(*bench.notices.sized.lock().unwrap(), []);
    assert_eq!(
        bench.launch.sizes.lock().unwrap().len(),
        2,
        "no context read"
    );
}

/// A size the daemon did not post is asked again after the member's next wake past it.
#[test]
fn a_size_the_daemon_refused_is_asked_again_at_the_next_wake_past_it() {
    let bench = Bench::peer();
    *bench.launch.sizes.lock().unwrap() = VecDeque::from([Some(400_000), Some(400_000)]);
    bench.notices.refuses.store(true, Ordering::SeqCst);
    let ringer = bench.ringer();
    assert_eq!(bench.wake_for(&ringer, 1), Ran::Woke);
    assert_eq!(bench.ring().large, BTreeMap::new());
    bench.notices.refuses.store(false, Ordering::SeqCst);
    assert_eq!(bench.wake_for(&ringer, 2), Ran::Woke);
    assert_eq!(
        *bench.notices.sized.lock().unwrap(),
        [Bench::sized(400_000), Bench::sized(400_000)]
    );
    assert_eq!(
        bench.ring().large,
        BTreeMap::from([(member(PEER), 400_000)])
    );
}

/// An earlier ringer's wake whose transcript names the conversation it continued is sized as this ringer's own are.
#[test]
fn an_earlier_ringer_s_wake_that_answered_is_sized() {
    let bench = Bench::peer();
    bench.left(&launched_earlier());
    *bench.launch.continued.lock().unwrap() = Some(conversation(CONVERSATION));
    *bench.launch.sizes.lock().unwrap() = VecDeque::from([Some(400_000)]);
    bench.ringer().tick(None).unwrap();
    assert_eq!(
        *bench.notices.sized.lock().unwrap(),
        [Bench::sized(400_000)]
    );
}

impl Bench {
    /// `local_peer`'s next wakes, each after the retry wait of the one before, which end as `ends` says: after each, the
    /// members of whose failed wake the leads were told.
    fn unwoken_after(&self, ringer: &Ringer, ends: &[Result<(), &str>]) -> Vec<usize> {
        let mut told = Vec::new();
        for end in ends {
            let n = *self.hands.0.lock().unwrap() / RETRY.as_secs() + 1;
            let end = end
                .map(|()| None)
                .map_err(|why| WakeEnd::Failed(why.to_owned()));
            self.launch.ends.lock().unwrap().push_back(end);
            self.mail
                .owes("peer", &[(&format!("M-{:06}", 200_000 + n), false)]);
            assert_eq!(self.tick(ringer).len(), 1, "wake {n}");
            *self.hands.0.lock().unwrap() += RETRY.as_secs();
            told.push(self.notices.unwoken.lock().unwrap().len());
        }
        told
    }
}

/// Breaks: tell of each failure; tell of a new reason as of the old one; keep a reason for good.
#[test]
fn the_leads_hear_once_of_a_reason_while_wakes_fail_for_it() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    let (gone, signed_out) = (Err("no claude"), Err("signed out"));
    let told =
        bench.unwoken_after(&ringer, &[Ok(()), gone, gone, signed_out, Ok(()), gone]);
    assert_eq!(told, [0, 1, 1, 2, 2, 2]);
    assert_eq!(
        bench.notices.unwoken.lock().unwrap()[0],
        UnwokenAsk {
            member: member(PEER)
        }
    );
    *bench.hands.0.lock().unwrap() += OVER.as_secs();
    assert_eq!(bench.unwoken_after(&ringer, &[gone]), [3], "it came back");
}

/// One fault that fails the wakes of two members together is one notice, though the daemon answers the first late; for a
/// member whose wake fails for it after it was over, there is another. Breaks: mark a reason as told once the daemon
/// answered; keep it while its first member is not woken again.
#[test]
fn wakes_that_fail_together_are_one_notice() {
    let staff = Roster {
        sessions: BTreeMap::from([
            ("peer".into(), PEER.into()),
            ("other".into(), OTHER.into()),
        ]),
        ..Roster::default()
    };
    let bench = Bench::new(staff, Machine::default(), Doorbell::default());
    bench.starts_from(&resumed(&[PEER, OTHER]));
    let ringer = bench.ringer();
    let fails = || {
        let failed = WakeEnd::Failed("no claude".into());
        bench.launch.ends.lock().unwrap().push_back(Err(failed));
    };
    fails();
    fails();
    bench.mail.owes("peer", &[("M-200001", false)]);
    bench.mail.owes("other", &[("M-200002", false)]);
    let (asked, first_asks) = mpsc::channel();
    let (answers, answered) = mpsc::channel();
    *bench.notices.slow.lock().unwrap() = Some((asked, answered));
    let wakes = ringer.tick(bench.mail.due().as_deref()).unwrap().wakes;
    let [first, second] = &wakes[..] else {
        panic!("two wakes: {wakes:?}")
    };
    thread::scope(|scope| {
        scope.spawn(|| ringer.run(first, &|| ()).unwrap());
        first_asks.recv().unwrap();
        ringer.run(second, &|| ()).unwrap();
        answers.send(()).unwrap();
    });
    assert_eq!(bench.notices.unwoken.lock().unwrap().len(), 1);

    *bench.hands.0.lock().unwrap() += OVER.as_secs();
    fails();
    bench.mail.owes("peer", &[]);
    assert_eq!(bench.tick(&ringer).len(), 1);
    assert_eq!(
        bench.notices.unwoken.lock().unwrap()[1..],
        [UnwokenAsk {
            member: member(OTHER)
        }]
    );
}

/// Break: count a notice as told that the daemon refused.
#[test]
fn a_failed_wake_the_daemon_did_not_tell_of_is_asked_again_at_the_next() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.notices.refuses.store(true, Ordering::SeqCst);
    assert_eq!(bench.unwoken_after(&ringer, &[Err("no claude")]), [1]);
    bench.notices.refuses.store(false, Ordering::SeqCst);
    assert_eq!(
        bench.unwoken_after(&ringer, &[Err("no claude"), Err("no claude")]),
        [2, 2]
    );
}

/// A restart of the Mac cuts a wake, which runs again at once. Break: tell of any wake that ended without a result.
#[test]
fn a_cut_wake_is_not_told_of() {
    let bench = Bench::peer();
    let cut = WakeEnd::Cut("claude was stopped".into());
    bench
        .launch
        .ends
        .lock()
        .unwrap()
        .push_back(Err(cut.clone()));
    assert_eq!(bench.wake_for(&bench.ringer(), 1), Ran::Ended(cut));
    assert_eq!(*bench.notices.unwoken.lock().unwrap(), []);
}
