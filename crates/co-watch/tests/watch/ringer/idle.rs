//! A live session that sits idle on what should have moved it: messages it was rung for, or a turn its plan's limit ended.

use std::sync::atomic::Ordering;

use co_core::At;
use co_messages::envelope::{LimitedAsk, UnheardAsk};
use co_watch::ring::{IDLE_LIMIT, Ringer};
use jiff::Timestamp;

use super::{Bench, CONVERSATION, NEWER, PEER, id, member};

impl Bench {
    /// `local_peer`'s live session, idle since the bench started.
    fn idle_peer() -> Bench {
        let bench = Bench::peer();
        bench.machine.runs(77, Some(PEER), CONVERSATION);
        bench.idle_since(0);
        bench
    }

    /// The live session's last record is of `seconds` past the start.
    fn idle_since(&self, seconds: i64) {
        let start = Timestamp::from(Bench::now()).as_millisecond();
        let mut records = self.machine.records.lock().unwrap();
        records.last_mut().unwrap().updated_at = Some(start + seconds * 1000);
        drop(records);
    }

    fn status(&self, status: Option<&str>) {
        let mut records = self.machine.records.lock().unwrap();
        records.last_mut().unwrap().status = status.map(str::to_owned);
        drop(records);
    }

    /// Ticks at `seconds` past the start.
    fn tick_at(&self, ringer: &Ringer, seconds: i64) {
        *self.hands.0.lock().unwrap() = seconds;
        assert_eq!(self.tick(ringer), [], "a live session is not woken");
    }

    fn rings(&self) -> usize {
        self.doorbell.rung.lock().unwrap().len()
    }

    /// The plan's limit ended the last turn of `local_peer`'s session.
    fn hits_its_limit(&self) {
        self.machine.limited.lock().unwrap().insert(CONVERSATION.to_owned());
    }

    /// Another member's turn ended normally, and the loop ticks at `seconds` past the start.
    fn served_at(&self, ringer: &Ringer, seconds: i64) {
        ringer.serves();
        self.tick_at(ringer, seconds);
    }

    /// How many times `local_peer` was told to go on.
    fn told_to_go_on(&self) -> usize {
        let limited = self.notices.limited.lock().unwrap();
        assert!(limited.iter().all(|ask| *ask == LimitedAsk { member: member(PEER) }));
        limited.len()
    }
}

/// Seconds of [`IDLE_LIMIT`].
fn limit() -> i64 {
    IDLE_LIMIT.as_secs()
}

/// A session idle on a message it was rung for is rung a second time, and then the message's sender is told, each once.
#[test]
fn a_session_idle_on_a_rung_message_is_rung_again_and_then_its_sender_is_told() {
    let bench = Bench::idle_peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    bench.tick_at(&ringer, 0);
    bench.tick_at(&ringer, limit() - 1);
    assert_eq!(bench.rings(), 1, "not before it sat idle long enough");
    bench.tick_at(&ringer, limit());
    bench.tick_at(&ringer, 2 * limit() - 1);
    assert_eq!(bench.rings(), 2, "rung a second time, once");
    assert_eq!(*bench.notices.unheard.lock().unwrap(), []);
    bench.tick_at(&ringer, 2 * limit());
    bench.tick_at(&ringer, 4 * limit());
    let told = UnheardAsk {
        member: member(PEER),
        ids: vec![id("M-200001")],
    };
    assert_eq!(
        *bench.notices.unheard.lock().unwrap(),
        [told],
        "its sender is told once"
    );
    assert_eq!(bench.rings(), 2);
}

/// The steps outlive the ringer: one started between them takes the next, not the first again.
#[test]
fn a_restarted_ringer_goes_on_from_the_step_the_last_one_took() {
    let bench = Bench::idle_peer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    bench.tick_at(&bench.ringer(), 0);
    bench.tick_at(&bench.ringer(), limit());
    bench.tick_at(&bench.ringer(), 2 * limit());
    bench.tick_at(&bench.ringer(), 3 * limit());
    assert_eq!(bench.rings(), 2);
    assert_eq!(bench.notices.unheard.lock().unwrap().len(), 1);
}

/// A session in a turn, one idle for less than the wait, a paused one and one whose plan's limit ended its turn are
/// not rung a second time.
#[test]
fn a_session_that_may_still_hear_its_ring_is_left_alone() {
    let bench = Bench::idle_peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    bench.tick_at(&ringer, 0);
    bench.status(Some("busy"));
    bench.tick_at(&ringer, limit());
    bench.status(None);
    bench.idle_since(limit());
    bench.tick_at(&ringer, 2 * limit() - 1);
    bench.hits_its_limit();
    bench.tick_at(&ringer, 2 * limit());
    assert_eq!(bench.rings(), 1);
    bench.machine.limited.lock().unwrap().clear();
    bench.staff.paused.lock().unwrap().insert(PEER.to_owned());
    bench.tick_at(&ringer, 2 * limit());
    assert_eq!(bench.rings(), 1);
    bench.staff.paused.lock().unwrap().clear();
    bench.tick_at(&ringer, 2 * limit());
    assert_eq!(bench.rings(), 2, "idle long enough, with a plan that answers");
}

/// A new message rings it as any does, and starts the steps over for all it has not read.
#[test]
fn a_new_message_starts_the_steps_over() {
    let bench = Bench::idle_peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    bench.tick_at(&ringer, 0);
    bench.mail.owes("peer", &[("M-200001", false), ("M-200002", false)]);
    bench.tick_at(&ringer, limit() - 1);
    bench.tick_at(&ringer, limit());
    assert_eq!(bench.rings(), 2, "the new message's own ring");
    bench.tick_at(&ringer, 2 * limit() - 1);
    assert_eq!(bench.rings(), 3, "and the second for both");
}

/// Senders the daemon could not tell are told at a later tick.
#[test]
fn senders_the_daemon_refused_to_tell_are_told_later() {
    let bench = Bench::idle_peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    bench.tick_at(&ringer, 0);
    bench.tick_at(&ringer, limit());
    bench.notices.refuses.store(true, Ordering::SeqCst);
    bench.tick_at(&ringer, 2 * limit());
    bench.notices.refuses.store(false, Ordering::SeqCst);
    bench.tick_at(&ringer, 2 * limit() + 60);
    bench.tick_at(&ringer, 2 * limit() + 120);
    assert_eq!(
        bench.notices.unheard.lock().unwrap().len(),
        2,
        "the refused ask and the answered one"
    );
}

/// A session with nothing due, idle since its plan's limit ended its turn, is told to go on once another turn ends,
/// one time for each such stop.
#[test]
fn a_session_the_limit_stopped_with_nothing_due_is_told_to_go_on_once_a_plan_answers() {
    let bench = Bench::idle_peer();
    let ringer = bench.ringer();
    bench.hits_its_limit();
    bench.served_at(&ringer, limit() - 1);
    bench.tick_at(&ringer, limit());
    assert_eq!(bench.told_to_go_on(), 0, "no turn ended since it sat idle long enough");
    bench.served_at(&ringer, limit());
    bench.served_at(&ringer, 2 * limit());
    assert_eq!(bench.told_to_go_on(), 1, "once for this stop");
    bench.idle_since(3 * limit());
    bench.served_at(&ringer, 4 * limit());
    assert_eq!(bench.told_to_go_on(), 2, "the limit ended a later turn too");
}

/// A session whose last turn ended well, one in a turn, a paused one and one with a message due are not told to go on.
#[test]
fn only_a_session_the_limit_left_with_nothing_due_is_told_to_go_on() {
    let bench = Bench::idle_peer();
    let ringer = bench.ringer();
    bench.served_at(&ringer, limit());
    bench.hits_its_limit();
    bench.status(Some("busy"));
    bench.served_at(&ringer, limit());
    bench.status(None);
    bench.staff.paused.lock().unwrap().insert(PEER.to_owned());
    bench.served_at(&ringer, limit());
    bench.staff.paused.lock().unwrap().clear();
    bench.mail.owes("peer", &[("M-200001", false)]);
    bench.served_at(&ringer, limit());
    assert_eq!(bench.told_to_go_on(), 0);
    bench.mail.owes("peer", &[]);
    bench.served_at(&ringer, limit());
    assert_eq!(bench.told_to_go_on(), 1);
}

/// A stopped member the daemon refused to tell is told when the next turn ends.
#[test]
fn a_stopped_member_the_daemon_refused_to_tell_is_told_at_the_next_turn_s_end() {
    let bench = Bench::idle_peer();
    let ringer = bench.ringer();
    bench.hits_its_limit();
    bench.notices.refuses.store(true, Ordering::SeqCst);
    bench.served_at(&ringer, limit());
    bench.notices.refuses.store(false, Ordering::SeqCst);
    bench.served_at(&ringer, limit());
    bench.served_at(&ringer, limit());
    assert_eq!(bench.told_to_go_on(), 2, "the refused ask and the answered one");
}

/// Two live processes of one member: it is idle since the later of their records, and in a turn while either is.
#[test]
fn a_member_with_two_live_processes_is_idle_since_the_later_one() {
    let bench = Bench::idle_peer();
    bench.machine.runs(78, Some(PEER), NEWER);
    bench.idle_since(60);
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    bench.tick_at(&ringer, 0);
    bench.tick_at(&ringer, limit() + 59);
    assert_eq!(bench.rings(), 1);
    bench.tick_at(&ringer, limit() + 60);
    assert_eq!(bench.rings(), 2);
}

/// `at` as a second past the start reads: the ring's time is saved with it.
#[test]
fn a_ring_is_saved_with_its_time() {
    let bench = Bench::idle_peer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    bench.tick_at(&bench.ringer(), 5);
    let at = Timestamp::from(Bench::now()) + jiff::SignedDuration::from_secs(5);
    assert_eq!(bench.ring().rung[&member(PEER)].at, Some(At::from(at)));
}
