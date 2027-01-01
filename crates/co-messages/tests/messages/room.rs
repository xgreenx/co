//! The mailroom shared by the daemon's answers: a waiter wakes on the change it waits for, a deadline ends a wait that
//! found nothing, and a read answers while an append syncs.

use std::{
    fs::File,
    io,
    sync::{
        Arc,
        Mutex,
        mpsc,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    Whole as _,
};
use co_messages::messages::{
    mailroom::{
        History,
        Mailroom,
    },
    record::{
        MessageId,
        Record,
        Sent,
    },
    room::Room,
};
use tempfile::TempDir;

const DEV: &str = "local_dev";
const LEAD: &str = "local_lead";

/// Long enough that only a wait that never wakes reaches it.
const BOUND: Duration = Duration::from_secs(10);
/// How long a look that should wait for the guard is given to get the lock regardless.
const LOOK: Duration = Duration::from_millis(300);

/// A message from the lead to the developer.
struct Message(u32);

impl Message {
    /// The daemon's first message: the only range its mailroom appends.
    fn daemon() -> Message {
        let number = MessageId::DAEMON.to_string();
        Message(
            number
                .trim_start_matches("M-")
                .parse()
                .unwrap_or_else(|e| panic!("{e}")),
        )
    }

    fn id(&self) -> MessageId {
        format!("M-{:04}", self.0)
            .parse()
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// Its id, while the developer has it unread in `mailroom`.
    fn unread(&self, mailroom: &Mailroom) -> Option<MessageId> {
        let id = self.id();
        mailroom
            .inbox(DEV)
            .unread()
            .any(|sent| sent.id == id)
            .then_some(id)
    }

    fn record(&self) -> Record {
        Record::Sent(Sent {
            id: self.id(),
            at: "2026-12-17T19:00:00+00:00"
                .parse::<At>()
                .unwrap_or_else(|e| panic!("{e}")),
            sender: LEAD.into(),
            name: LEAD.into(),
            to: vec![DEV.into()],
            address: DEV.into(),
            text: format!("message {}", self.0),
            meeting: None,
            notice: false,
            no_deadline: false,
            answer: false,
            reply: None,
            asks_back: false,
            acts: Vec::new(),
            files: Vec::new(),
            moved_from: None,
            follows: None,
            offer: false,
            wake: None,
            about: None,
            from: None,
            teller: None,
        })
    }
}

/// A room over a mailroom started from one message, and the folder that holds its log.
fn room() -> (TempDir, Arc<Room>) {
    let (folder, mailroom) = mailroom();
    (folder, Arc::new(Room::of(mailroom)))
}

/// A mailroom started from one message, and the folder that holds its log.
fn mailroom() -> (TempDir, Mailroom) {
    let folder = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let line = Message(1).record().line().unwrap_or_else(|e| panic!("{e}")) + "\n";
    let history = History {
        tasks: "9a8b7c".into(),
        log: line.into_bytes(),
    };
    let at = "2026-12-17T19:00:00+00:00"
        .parse()
        .unwrap_or_else(|e| panic!("{e}"));
    let mailroom = Mailroom::start(&folder.path().join("messages"), &history, at)
        .unwrap_or_else(|e| panic!("{e}"));
    (folder, mailroom)
}

/// A sync a test holds: it says when an append reached it, then syncs on the test's word, or once the test dropped
/// its end.
struct HeldSync {
    reached: mpsc::Sender<()>,
    go: Mutex<mpsc::Receiver<()>>,
}

impl HeldSync {
    fn sync(&self, file: &File) -> io::Result<()> {
        let _ = self.reached.send(());
        let go = self.go.lock().whole();
        let _ = go.recv();
        drop(go);
        file.sync_data()
    }
}

/// A read of the mailroom answers while an append's sync is held, and finds the appended line only once the sync
/// ended: the append writes and syncs under the writers' lock alone, and folds the line in after. Break: the write and
/// its sync under the mailroom's lock; the read waits for them.
#[test]
fn a_read_answers_while_an_appends_sync_is_held_and_finds_the_line_after_it() {
    let (reached, reaching) = mpsc::channel();
    let (go, going) = mpsc::channel();
    let held = HeldSync {
        reached,
        go: Mutex::new(going),
    };
    let (_folder, mailroom) = mailroom();
    let room = Arc::new(Room::of(mailroom.syncing(move |file| held.sync(file))));
    let appending = thread::spawn({
        let room = Arc::clone(&room);
        move || room.add(vec![Message::daemon().record()])
    });
    reaching
        .recv_timeout(BOUND)
        .unwrap_or_else(|e| panic!("the append never reached its sync: {e}"));
    let (answers, answer) = mpsc::channel();
    thread::spawn({
        let room = Arc::clone(&room);
        move || answers.send(room.read(|mailroom| Message::daemon().unread(mailroom)))
    });
    let read = answer.recv_timeout(BOUND);
    go.send(()).unwrap_or_else(|e| panic!("{e}"));
    let appended = appending
        .join()
        .unwrap_or_else(|_| panic!("the append panicked"));
    assert_eq!(
        read,
        Ok(None),
        "the read waited for the append's sync, or found its line before the sync"
    );
    assert!(appended.is_ok(), "{appended:?}");
    assert_eq!(
        room.read(|mailroom| Message::daemon().unread(mailroom)),
        Some(Message::daemon().id())
    );
}

#[test]
fn a_waiter_wakes_on_the_append_it_waits_for() {
    let (_folder, room) = room();
    let (waiting, looked) = mpsc::channel();
    let (found, woke) = mpsc::channel();
    let waiter = Arc::clone(&room);
    thread::spawn(move || {
        let second = Message::daemon();
        // Past the bound below, so only the append's notify wakes it in time.
        let id = waiter.wait(Instant::now() + 2 * BOUND, |mailroom| {
            // Sent under the lock, so the append below can only land once this waiter waits.
            let _ = waiting.send(());
            second.unread(mailroom)
        });
        let _ = found.send(id);
    });
    looked
        .recv_timeout(BOUND)
        .unwrap_or_else(|e| panic!("the waiter never looked: {e}"));
    room.add(vec![Message::daemon().record()])
        .unwrap_or_else(|e| panic!("{e}"));
    let id = woke
        .recv_timeout(BOUND)
        .unwrap_or_else(|e| panic!("the waiter never woke: {e}"));
    assert_eq!(id, Some(Message::daemon().id()));
    assert_eq!(
        room.read(|mailroom| Message(1).unread(mailroom)),
        Some(Message(1).id())
    );
}

#[test]
fn a_wait_past_its_deadline_finds_what_is_there_or_nothing() {
    let (_folder, room) = room();
    let (found, woke) = mpsc::channel();
    let waiter = Arc::clone(&room);
    thread::spawn(move || {
        let past = Instant::now();
        let there = waiter.wait(past, |mailroom| Message(1).unread(mailroom));
        let missing = waiter.wait(past, |mailroom| Message(2).unread(mailroom));
        let _ = found.send((there, missing));
    });
    let (there, missing) = woke
        .recv_timeout(BOUND)
        .unwrap_or_else(|e| panic!("the wait never ended: {e}"));
    assert_eq!(there, Some(Message(1).id()));
    assert_eq!(missing, None);
}

/// A guard that says when its drop starts, then waits for the test's word.
struct Held {
    dropping: mpsc::Sender<()>,
    go: mpsc::Receiver<()>,
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.dropping.send(());
        let _ = self.go.recv_timeout(BOUND);
    }
}

#[test]
fn a_wait_lets_its_held_guard_go_before_the_mailroom_s_lock() {
    let (_folder, room) = room();
    let (dropping, dropped) = mpsc::channel();
    let (go, wait) = mpsc::channel();
    let waiter = Arc::clone(&room);
    let waited = thread::spawn(move || {
        let held = Held { dropping, go: wait };
        waiter.wait_holding(Instant::now(), |mailroom| Message(1).unread(mailroom), held)
    });
    dropped
        .recv_timeout(BOUND)
        .unwrap_or_else(|e| panic!("the guard never dropped: {e}"));
    let (looked, look) = mpsc::channel();
    let reader = Arc::clone(&room);
    thread::spawn(move || {
        reader.read(|_| ());
        let _ = looked.send(());
    });
    assert!(
        look.recv_timeout(LOOK).is_err(),
        "another answer looked at the mailroom before the guard was let go"
    );
    go.send(()).unwrap_or_else(|e| panic!("{e}"));
    look.recv_timeout(BOUND)
        .unwrap_or_else(|e| panic!("the look never got the lock: {e}"));
    let id = waited
        .join()
        .unwrap_or_else(|_| panic!("the waiter panicked"));
    assert_eq!(id, Some(Message(1).id()));
}
