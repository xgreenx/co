//! The ringer's notices through the daemon once a wake ended: Python's `hand_over` and `sized`.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::Ordering;

use co_core::At;
use co_messages::envelope::{COMPACT_WINDOW, HandoverAsk, MessageId, SizedAsk, WOKEN_LIMIT};
use co_watch::ring::{Ran, RingState, Ringer, WakeEnd};

use super::{Bench, CONVERSATION, PEER, conversation, id, launched_earlier, member};

impl Bench {
    /// The app resumes `local_peer`'s session while the next wake's claude runs.
    fn resumed_beside(&self) {
        let machine = self.machine.clone();
        *self.launch.meanwhile.lock().unwrap() = Some(Box::new(move || machine.runs(78, Some(PEER), CONVERSATION)));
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
        }
    }

    /// Owes `local_peer` `n` messages and runs the wake a tick claims for the newest.
    fn wake_for(&self, ringer: &Ringer, n: usize) -> Ran {
        let owed: Vec<String> = (1..=n).map(|i| format!("M-{:06}", 400_000 + i)).collect();
        let ids: Vec<(&str, bool)> = owed.iter().map(|i| (i.as_str(), false)).collect();
        self.mail.owes("peer", &ids);
        let mut ran = self.tick(ringer);
        assert_eq!(ran.len(), 1, "one wake for M-{:06}", 400_000 + n);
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
    assert_eq!(bench.wake_for(&ringer, 1), Ran::Woke, "the wake runs to its end");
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
    bench.launch.ends.lock().unwrap().push_back(Err(failed.clone()));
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
    bench.launch.ends.lock().unwrap().push_back(Err(failed.clone()));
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
        .map(|i| id(&format!("M-{:06}", 400_000 + i)))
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
fn an_earlier_ringer_s_wake_that_ended_beside_a_live_session_is_handed_over_before_its_record_ends() {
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
fn the_managers_hear_once_when_a_wake_s_context_passes_the_notice_and_again_only_after_it_fell() {
    let bench = Bench::peer();
    let sizes = [90_000, COMPACT_WINDOW, COMPACT_WINDOW + 1, 450_000, 80_000, 400_000].map(Some);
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
        [Bench::sized(COMPACT_WINDOW + 1), Bench::sized(400_000)]
    );
    assert_eq!(bench.ring().large, BTreeMap::from([(member(PEER), 400_000)]));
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
    assert_eq!(bench.launch.sizes.lock().unwrap().len(), 2, "no context read");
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
    assert_eq!(bench.ring().large, BTreeMap::from([(member(PEER), 400_000)]));
}

/// An earlier ringer's wake whose transcript names the conversation it continued is sized as this ringer's own are.
#[test]
fn an_earlier_ringer_s_wake_that_answered_is_sized() {
    let bench = Bench::peer();
    bench.left(&launched_earlier());
    *bench.launch.continued.lock().unwrap() = Some(conversation(CONVERSATION));
    *bench.launch.sizes.lock().unwrap() = VecDeque::from([Some(400_000)]);
    bench.ringer().tick(None).unwrap();
    assert_eq!(*bench.notices.sized.lock().unwrap(), [Bench::sized(400_000)]);
}
