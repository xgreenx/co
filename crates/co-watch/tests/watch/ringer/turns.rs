//! The loop: what wakes it, and what it asks for meanwhile.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use co_core::daemon::{Daemon, Reply, Unanswered};
use co_fixtures::member_name;
use co_fixtures::staff::held;
use co_messages::envelope::{Due, DueAsk, DueSet, Prompting, Seq, WaitRoute};
use co_watch::ring::{HOLD_GRACE, WAKE_LIMIT};
use co_watch::ringing::Ringing;
use jiff::Timestamp;
use serde_json::value::{RawValue, to_raw_value};

use crate::ring::member;

use super::{Bench, CONVERSATION, Machine, PEER, id, launched_earlier};

/// `msg.due` as the daemon answers it: at once when its log is past the ask's `after`, else at
/// its next append. Each ask is kept.
#[derive(Default)]
struct Appends {
    log: Mutex<(u64, Vec<Due>)>,
    appended: Condvar,
    asks: Mutex<Vec<DueAsk>>,
    asked: Condvar,
}

impl Appends {
    /// Appends one record that makes `name`'s unread prompting messages `ids`.
    fn append(&self, name: &str, ids: &[&str]) {
        let mut log = self.log.lock().unwrap();
        log.0 += 1;
        log.1.retain(|d| d.name.as_str() != name);
        log.1.push(Due {
            name: member_name(name),
            session: member(&format!("local_{name}")),
            ids: ids
                .iter()
                .map(|i| Prompting {
                    id: id(i),
                    summons: false,
                })
                .collect(),
        });
        self.appended.notify_all();
    }

    /// Waits until `n` asks came.
    #[track_caller]
    fn wait_for_asks(&self, n: usize) {
        drop(self.asked.until(&self.asks, |asks| asks.len() >= n));
    }
}

impl Daemon for Appends {
    fn ask_line(&self, route: &str, ask: &RawValue, deadline: Duration) -> Result<Box<RawValue>, Unanswered> {
        assert_eq!(route, "msg.due");
        let ask: DueAsk = serde_json::from_str(ask.get()).expect("a msg.due ask");
        self.asks.lock().unwrap().push(ask);
        self.asked.notify_all();
        let log = self.log.lock().unwrap();
        let (log, _) = self
            .appended
            .wait_timeout_while(log, deadline, |log| log.0 <= ask.after.0)
            .unwrap();
        let set = DueSet {
            seq: Seq(log.0),
            served: 0,
            due: log.1.clone(),
            opens: None,
        };
        Ok(to_raw_value(&Reply::Answer(set)).expect("a due set's line"))
    }
}

/// How soon the loop acts on an event it hears, on the slowest machine. One it does not hear costs it the rest of its
/// ask, [`WaitRoute::POLL`].
const HEARD_WITHIN: Duration = Duration::from_secs(30);

/// Waiting for what a stand-in keeps.
trait Until {
    /// What `kept` holds once `came` is true of it; the test fails after [`HEARD_WITHIN`].
    fn until<'k, T: Debug>(&self, kept: &'k Mutex<T>, came: impl Fn(&T) -> bool) -> MutexGuard<'k, T>;
}

impl Until for Condvar {
    #[track_caller]
    fn until<'k, T: Debug>(&self, kept: &'k Mutex<T>, came: impl Fn(&T) -> bool) -> MutexGuard<'k, T> {
        let (kept, late) = self
            .wait_timeout_while(kept.lock().unwrap(), HEARD_WITHIN, |kept| !came(kept))
            .unwrap();
        assert!(!late.timed_out(), "after {HEARD_WITHIN:?} still {:?}", *kept);
        kept
    }
}

impl Bench {
    /// The loop over this bench's ringer, asking `daemon`, hearing the changes of the staff log.
    fn ringing<D: Daemon + Send + Sync + 'static>(&self, daemon: &Arc<D>) -> Ringing {
        let staff = self.staff_log();
        fs::create_dir_all(staff.parent().unwrap()).unwrap();
        fs::write(&staff, "").unwrap();
        let follow = [staff];
        Ringing::start(Arc::new(self.ringer()), daemon.clone(), self.hands.clone(), &follow).unwrap()
    }

    /// Replaces the staff log by a rename over it, as `git checkout` restores it.
    fn staff_saves(&self) {
        let log = self.staff_log();
        fs::write(log.with_extension("new"), "").unwrap();
        fs::rename(log.with_extension("new"), log).unwrap();
    }

    /// Does `change` to the followed files while the loop waits; back once the loop heard it and followed them anew.
    #[track_caller]
    fn heard(&self, change: impl FnOnce()) {
        let before = *self.staff.done.lock().unwrap();
        change();
        drop(self.staff.ticked.until(&self.staff.done, |done| *done > before));
    }

    /// The staff log, where the owner's hold is appended.
    fn staff_log(&self) -> PathBuf {
        self.home.path().join("tasks").join("staff").join("events.jsonl")
    }

    /// An earlier ringer's wake of the peer, for one message, whose claude is a real child that runs until killed.
    fn adopts(&self) -> Child {
        let claude = Command::new("sleep").arg("120").spawn().unwrap();
        let pid = claude.id();
        let mut earlier = launched_earlier();
        if let Some(waking) = earlier.wakes.get_mut(&member(PEER)) {
            (waking.pid, waking.proc_start) = (Some(pid), Some(format!("start {pid}")));
        }
        self.left(&earlier);
        self.machine.starts(pid);
        claude
    }
}

/// A loop turning on a thread of its own until stopped.
struct Turning {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Turning {
    fn start(mut ringing: Ringing) -> Turning {
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let thread = thread::spawn(move || {
            while !stopping.load(Ordering::SeqCst) {
                ringing.turn();
            }
        });
        Turning { stop, thread }
    }

    /// Stops it at the end of its turn, which `heard` gives an event to end.
    fn stop(self, heard: impl FnOnce()) {
        self.stop.store(true, Ordering::SeqCst);
        heard();
        self.thread.join().unwrap();
    }
}

/// Kills `claude` once `daemon` holds `asks` asks, with the bench's record of it; when it was killed.
fn kill_after(asks: usize, daemon: &Arc<Appends>, machine: &Arc<Machine>, mut claude: Child) -> JoinHandle<Instant> {
    let (daemon, machine) = (daemon.clone(), machine.clone());
    thread::spawn(move || {
        daemon.wait_for_asks(asks);
        machine.running.lock().unwrap().clear();
        claude.kill().unwrap();
        let killed = Instant::now();
        claude.wait().unwrap();
        killed
    })
}

/// `msg.due` refused after its ask waited: the fake clock moves `waited` while the ask is pending, as a long wait
/// does, then the daemon refuses. Each ask is kept.
struct Refuses {
    hands: Arc<Hands>,
    waited: i64,
    asks: Mutex<Vec<DueAsk>>,
}

impl Daemon for Refuses {
    fn ask_line(&self, route: &str, ask: &RawValue, _deadline: Duration) -> Result<Box<RawValue>, Unanswered> {
        assert_eq!(route, "msg.due");
        let ask = serde_json::from_str(ask.get()).expect("a msg.due ask");
        self.asks.lock().unwrap().push(ask);
        *self.hands.0.lock().unwrap() += self.waited;
        Err(Unanswered::Refused("the daemon refuses".into()))
    }
}

/// A due ask refused after a 59 s wait retries [`WaitRoute::POLL`] after the refusal, not after the
/// ask was sent: a turn a minute after the ask went out, one second after its refusal, asks nothing.
#[test]
fn a_refused_due_ask_retries_a_minute_after_the_refusal_not_after_the_ask() {
    let bench = Bench::peer();
    let daemon = Arc::new(Refuses {
        hands: bench.hands.clone(),
        waited: 59,
        asks: Mutex::default(),
    });
    let mut ringing = bench.ringing(&daemon);
    ringing.turn();
    *bench.hands.0.lock().unwrap() += 1;
    // The second turn waits for the retry; a save of the staff log ends it.
    bench.staff_saves();
    ringing.turn();
    *bench.hands.0.lock().unwrap() += 59;
    ringing.turn();
    // An ask tells when it was made: it waits a minute from then.
    let first = Timestamp::from(Bench::now()) + WaitRoute::POLL;
    let untils: Vec<Timestamp> = daemon.asks.lock().unwrap().iter().map(|ask| ask.until).collect();
    assert_eq!(untils, [first, first + Duration::from_secs(59) + WaitRoute::POLL]);
}

/// A turn reads the staff once, for its tick: the timed rules it waits by are the ringer's own.
#[test]
fn a_turn_reads_the_staff_once() {
    let bench = Bench::peer();
    // A live member is rung, not woken: a wake reads the hold again on its own thread, at any moment.
    bench.machine.runs(77, Some(PEER), CONVERSATION);
    let daemon = Arc::new(Appends::default());
    daemon.append("peer", &["M-200001"]);
    let mut ringing = bench.ringing(&daemon);
    let before = bench.staff.reads.load(Ordering::SeqCst);
    ringing.turn();
    assert_eq!(bench.staff.reads.load(Ordering::SeqCst) - before, 1);
}

/// An append the daemon answers wakes the loop, and a down member is woken for it.
#[test]
fn an_append_wakes_the_loop() {
    let bench = Bench::peer();
    let daemon = Arc::new(Appends::default());
    let mut ringing = bench.ringing(&daemon);
    let appender = thread::spawn(move || {
        daemon.wait_for_asks(1);
        daemon.append("peer", &["M-200001"]);
        Instant::now()
    });
    ringing.turn();
    let heard = Instant::now();
    assert!(heard.duration_since(appender.join().unwrap()) < HEARD_WITHIN);
    ringing.turn();
    assert_eq!(bench.launched(), [(CONVERSATION.into(), vec![id("M-200001")])]);
}

/// A rename over the staff log wakes the loop, with no append: a member the owner's hold
/// kept is woken once the log no longer holds it.
#[test]
fn a_staff_log_rename_wakes_the_loop() {
    let bench = Bench::peer();
    *bench.staff.hold.lock().unwrap() = true;
    let daemon = Arc::new(Appends::default());
    daemon.append("peer", &["M-200001"]);
    let mut ringing = bench.ringing(&daemon);
    ringing.turn();
    assert_eq!(bench.launched(), [], "held");
    let saver = {
        let (staff, log) = (bench.staff.clone(), bench.staff_log());
        thread::spawn(move || {
            daemon.wait_for_asks(2);
            *staff.hold.lock().unwrap() = false;
            fs::write(log.with_extension("new"), "").unwrap();
            fs::rename(log.with_extension("new"), log).unwrap();
            Instant::now()
        })
    };
    ringing.turn();
    let heard = Instant::now();
    assert!(heard.duration_since(saver.join().unwrap()) < HEARD_WITHIN);
    ringing.turn();
    assert_eq!(bench.launched(), [(CONVERSATION.into(), vec![id("M-200001")])]);
}

/// A staff log missing when the loop starts is heard once it is written, as its folder is followed
/// while it is missing: the member a hold kept is woken at the lift.
#[test]
fn a_staff_log_written_after_the_start_wakes_its_member() {
    let bench = Bench::peer();
    *bench.staff.hold.lock().unwrap() = true;
    let daemon = Arc::new(Appends::default());
    daemon.append("peer", &["M-200001"]);
    let ringing = bench.ringing(&daemon);
    fs::remove_file(bench.staff_log()).unwrap();
    let turning = Turning::start(ringing);
    daemon.wait_for_asks(2);
    assert_eq!(bench.launched(), [], "held");
    *bench.staff.hold.lock().unwrap() = false;
    bench.staff_saves();
    drop(bench.launch.runs.until(&bench.launch.ran, |ran| !ran.is_empty()));
    turning.stop(|| bench.staff_saves());
    assert_eq!(bench.launched(), [(CONVERSATION.into(), vec![id("M-200001")])]);
}

/// The staff log removed and written again, as `git checkout` restores it after a cut write, is followed
/// again, so a hold appended after it still asks a running wake to end.
#[test]
fn a_staff_log_written_again_is_followed_again() {
    let bench = Bench::peer();
    let mut claude = bench.adopts();
    let pid = claude.id();
    let daemon = Arc::new(Appends::default());
    daemon.append("peer", &["M-200001"]);
    let turning = Turning::start(bench.ringing(&daemon));
    daemon.wait_for_asks(2);
    let log = bench.staff_log();
    bench.heard(|| fs::remove_file(&log).unwrap());
    bench.heard(|| fs::write(&log, "").unwrap());
    *bench.staff.hold.lock().unwrap() = true;
    let mut file = fs::OpenOptions::new().append(true).open(&log).unwrap();
    writeln!(file, "{}", *HELD_LINE).unwrap();
    let machine = &bench.machine;
    let ended = machine.ends.until(&machine.ended, |ended| !ended.is_empty()).clone();
    turning.stop(|| bench.staff_saves());
    claude.kill().unwrap();
    claude.wait().unwrap();
    assert_eq!(ended, [(pid, false)], "asked to end");
}

/// A line appended to a staff log written anew, while the tick that heard the writing runs, is heard. Break: follow the
/// files after the tick, and the line waits for the next event, up to a minute.
#[test]
fn a_line_appended_during_the_tick_of_a_new_staff_log_is_heard() {
    let bench = Bench::peer();
    let daemon = Arc::new(Appends::default());
    let turning = Turning::start(bench.ringing(&daemon));
    daemon.wait_for_asks(1);
    let log = bench.staff_log();
    // A rename is one event, so no second tick of it runs what the next one is given.
    bench.heard(|| fs::rename(&log, bench.home.path().join("old")).unwrap());
    let (tell, told) = mpsc::channel();
    let append = {
        let (staff, log) = (bench.staff.clone(), log.clone());
        move || {
            *staff.meanwhile.lock().unwrap() = Some(Box::new(move || tell.send(()).unwrap()));
            let mut file = fs::OpenOptions::new().append(true).open(log).unwrap();
            writeln!(file, "{}", *HELD_LINE).unwrap();
        }
    };
    *bench.staff.meanwhile.lock().unwrap() = Some(Box::new(append));
    fs::write(&log, "").unwrap();
    told.recv_timeout(HEARD_WITHIN).expect("the line is heard");
    turning.stop(|| bench.staff_saves());
}

/// The events heard during a tick cost one more tick, not one each: a burst of saves of a followed file
/// costs a tick, and a tick reads the tasks for each due member.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "nothing tells that a save is queued, or that no tick is left"
)]
fn a_burst_heard_during_a_tick_costs_one_more_tick() {
    let bench = Bench::peer();
    let daemon = Arc::new(Appends::default());
    let turning = Turning::start(bench.ringing(&daemon));
    daemon.wait_for_asks(1);
    // A tick reads the hold, so it lasts until the test lets go of it, however long the saves take.
    let hold = bench.staff.hold.lock().unwrap();
    let (ticks, ticking) = mpsc::channel();
    *bench.staff.meanwhile.lock().unwrap() = Some(Box::new(move || ticks.send(()).unwrap()));
    bench.staff_saves();
    ticking.recv_timeout(HEARD_WITHIN).expect("a tick");
    for _ in 0..20 {
        bench.staff_saves();
        thread::sleep(Duration::from_millis(10));
    }
    thread::sleep(Duration::from_millis(500));
    drop(hold);
    thread::sleep(Duration::from_millis(500));
    let ticks = bench.staff.ticks.load(Ordering::SeqCst);
    turning.stop(|| bench.staff_saves());
    assert!(ticks <= 2, "{ticks} ticks");
}

/// A `msg.due` answer heard behind another event during a tick is applied by the next one: its member is
/// woken, and the loop asks again.
#[test]
fn a_due_answer_heard_in_a_burst_is_applied() {
    let bench = Arc::new(Bench::peer());
    let daemon = Arc::new(Appends::default());
    let turning = Turning::start(bench.ringing(&daemon));
    daemon.wait_for_asks(1);
    let burst = {
        let (bench, daemon) = (bench.clone(), daemon.clone());
        // The tick leaves each event time to be queued; one that comes later is heard by a later turn, and the member is
        // woken all the same.
        #[expect(clippy::disallowed_methods, reason = "nothing tells that an event is queued")]
        move || {
            bench.staff_saves();
            thread::sleep(Duration::from_millis(100));
            daemon.append("peer", &["M-200001"]);
            thread::sleep(Duration::from_millis(100));
        }
    };
    *bench.staff.meanwhile.lock().unwrap() = Some(Box::new(burst));
    bench.staff_saves();
    drop(bench.launch.runs.until(&bench.launch.ran, |ran| !ran.is_empty()));
    daemon.wait_for_asks(2);
    turning.stop(|| bench.staff_saves());
    assert_eq!(bench.launched(), [(CONVERSATION.into(), vec![id("M-200001")])]);
}

/// The owner's hold, appended to the staff log while a wake runs, asks that wake to end, with no append and
/// no wake's end: the loop hears the staff log.
#[test]
fn a_hold_appended_while_a_wake_runs_ends_it() {
    let bench = Bench::peer();
    let mut claude = bench.adopts();
    let pid = claude.id();
    let daemon = Arc::new(Appends::default());
    daemon.append("peer", &["M-200001"]);
    let mut ringing = bench.ringing(&daemon);
    ringing.turn();
    assert_eq!(bench.ring().wakes.len(), 1, "it runs");
    let holder = {
        let (staff, log) = (bench.staff.clone(), bench.staff_log());
        thread::spawn(move || {
            daemon.wait_for_asks(2);
            *staff.hold.lock().unwrap() = true;
            let mut file = fs::OpenOptions::new().append(true).open(log).unwrap();
            writeln!(file, "{}", *HELD_LINE).unwrap();
            Instant::now()
        })
    };
    ringing.turn();
    let heard = Instant::now();
    assert!(heard.duration_since(holder.join().unwrap()) < HEARD_WITHIN);
    assert_eq!(*bench.machine.ended.lock().unwrap(), [(pid, false)], "asked to end");
    claude.kill().unwrap();
    claude.wait().unwrap();
}

/// The owner's hold, appended after a wake's claude started and before its pid is saved, asks that wake to end: the
/// saved pid ticks the loop. Break: send no `Launched` event.
#[test]
fn a_hold_right_before_a_wakes_pid_is_saved_ends_it() {
    let bench = Bench::peer();
    let daemon = Arc::new(Appends::default());
    daemon.append("peer", &["M-200001"]);
    let mut ringing = bench.ringing(&daemon);
    let (appended, held) = mpsc::channel();
    let (save, saves) = mpsc::channel();
    let (over, ends) = mpsc::channel::<()>();
    let before = {
        let (staff, machine, log) = (bench.staff.clone(), bench.machine.clone(), bench.staff_log());
        move || {
            machine.starts(4242);
            *staff.hold.lock().unwrap() = true;
            let mut file = fs::OpenOptions::new().append(true).open(log).unwrap();
            file.write_all(format!("{}\n", *HELD_LINE).as_bytes()).unwrap();
            appended.send(()).unwrap();
            saves.recv_timeout(HEARD_WITHIN).unwrap();
        }
    };
    *bench.launch.pid.lock().unwrap() = Some(4242);
    *bench.launch.before.lock().unwrap() = Some(Box::new(before));
    // A claude no one asks to end ends by itself, which gives the turn below its event.
    *bench.launch.meanwhile.lock().unwrap() = Some(Box::new(move || {
        ends.recv_timeout(HEARD_WITHIN).ok();
    }));
    ringing.turn();
    held.recv_timeout(HEARD_WITHIN).unwrap();
    ringing.turn();
    assert!(bench.machine.ended.lock().unwrap().is_empty(), "no pid is known yet");
    let saved = Instant::now();
    save.send(()).unwrap();
    // macOS may tell of one append twice, as grown and as written, so a turn here may be the log's once more.
    while bench.machine.ended.lock().unwrap().is_empty() && saved.elapsed() < HEARD_WITHIN {
        ringing.turn();
    }
    assert_eq!(*bench.machine.ended.lock().unwrap(), [(4242, false)], "asked to end");
    assert!(saved.elapsed() < HEARD_WITHIN, "it ended by itself");
    over.send(()).unwrap();
}

/// A timed rule whose instant came between two ticks is due now, and once a tick answered it, it is no more. Break:
/// leave out the times before now.
#[test]
fn a_time_that_came_since_the_last_tick_is_due_now() {
    let bench = Bench::peer();
    bench.machine.starts(4242);
    bench.left(&launched_earlier());
    let ringer = bench.ringer();
    *bench.staff.hold.lock().unwrap() = true;
    let started = Timestamp::from(Bench::now());
    ringer.tick(None).unwrap();
    *bench.hands.0.lock().unwrap() = HOLD_GRACE.as_secs() - 1;
    ringer.tick(None).unwrap();
    *bench.hands.0.lock().unwrap() = HOLD_GRACE.as_secs() + 1;
    assert_eq!(ringer.next(), Some(started + HOLD_GRACE), "the kill");
    ringer.tick(None).unwrap();
    assert_eq!(*bench.machine.ended.lock().unwrap(), [(4242, false), (4242, true)]);
    assert_eq!(ringer.next(), Some(started + WAKE_LIMIT), "the kill is behind");
}

/// A hold as `co hold` appends it to the staff log.
static HELD_LINE: LazyLock<String> = LazyLock::new(|| held("2026-12-18T05:30:00+00:00", "u-1", "stop all"));

/// The exit of a wake an earlier ringer left settles it.
#[test]
fn an_adopted_wakes_exit_settles_it() {
    let bench = Bench::peer();
    let claude = bench.adopts();
    let daemon = Arc::new(Appends::default());
    daemon.append("peer", &["M-200001"]);
    let mut ringing = bench.ringing(&daemon);
    ringing.turn();
    assert_eq!(bench.ring().wakes.len(), 1, "it runs");
    let killer = kill_after(2, &daemon, &bench.machine, claude);
    ringing.turn();
    let heard = Instant::now();
    assert!(heard.duration_since(killer.join().unwrap()) < HEARD_WITHIN);
    assert_eq!(bench.ring().wakes, BTreeMap::new(), "settled");
}

/// With no append, the loop keeps one ask waiting, for at most [`WaitRoute::POLL`], however many other
/// events it hears meanwhile: here an earlier wake's exit, then the end of the wake that exit let start. The next ask
/// after the answer is past it.
#[test]
fn with_no_append_the_loop_keeps_one_ask_of_at_most_a_minute() {
    let bench = Bench::peer();
    let claude = bench.adopts();
    let daemon = Arc::new(Appends::default());
    daemon.append("peer", &["M-200001", "M-200002"]);
    let mut ringing = bench.ringing(&daemon);
    ringing.turn();
    let killer = kill_after(2, &daemon, &bench.machine, claude);
    ringing.turn();
    killer.join().unwrap();
    ringing.turn();
    assert_eq!(bench.launched(), [(CONVERSATION.into(), vec![id("M-200002")])]);
    let asks = daemon.asks.lock().unwrap().clone();
    let now = Timestamp::from(Bench::now());
    let minute = now + WaitRoute::POLL;
    assert_eq!(
        asks,
        [
            DueAsk {
                after: Seq(0),
                served: 0,
                until: minute
            },
            DueAsk {
                after: Seq(1),
                served: 0,
                until: minute
            }
        ]
    );
    daemon.append("peer", &["M-200003"]);
    ringing.turn();
    let releaser = {
        let daemon = daemon.clone();
        thread::spawn(move || {
            daemon.wait_for_asks(3);
            daemon.append("peer", &["M-200004"]);
        })
    };
    ringing.turn();
    releaser.join().unwrap();
    let after: Vec<Seq> = daemon
        .asks
        .lock()
        .unwrap()
        .iter()
        .map(|ask| ask.after)
        .take(3)
        .collect();
    assert_eq!(after, [Seq(0), Seq(1), Seq(2)], "no ask queued behind the one waiting");
}
