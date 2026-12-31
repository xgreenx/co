//! `msg.inbox`, `msg.find`, `msg.show`, `msg.read` and `queue.open` through their served routes: what a member reads
//! of its mail, what it may not read, what of it and of the lessons it owes holds its forward steps, and that the staff
//! is read with the mailroom's lock let go.

use std::{
    fs,
    io::Write as _,
    sync::{
        Arc,
        Mutex,
        mpsc::{
            self,
            Receiver,
            SyncSender,
        },
    },
    thread,
    time::Duration,
};

use co_core::{
    At,
    Refusal,
    TaskId,
    company::OWNER,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route,
    },
};
use co_fixtures::{
    clock::StoppedAt,
    member_name,
};
use co_messages::{
    answer::{
        Answer,
        Asking,
        Identify,
        Served,
    },
    envelope::{
        FindAsk,
        FindRoute,
        InboxAsk,
        InboxRoute,
        MessageId,
        ReadRoute,
        Received,
        Sender,
        ShowRoute,
        Sort,
    },
    files::Files,
    members::{
        Reach,
        Staff,
    },
    messages::{
        HELD,
        PANEL,
        WATCHER,
        mailroom::{
            History,
            Mailroom,
        },
        record::{
            Record,
            Sent,
            Wake,
        },
        room::Room,
    },
    msg::{
        acted::{
            Acts,
            OwedAct,
        },
        delivered::Deliveries,
        reads::Reading,
    },
    queue::{
        Item,
        OpenRoute,
        Owing,
    },
};
use co_store::roster::Directory;
use serde::{
    Serialize,
    de::DeserializeOwned,
};
use serde_json::value::to_raw_value;
use tempfile::TempDir;

use crate::messages::numbered as id;

const ME: &str = "local_me";
const LEAD: &str = "local_lead";
const OTHER: &str = "local_other";
const CALLER: Caller = Caller {
    pid: 4242,
    pid_version: 7,
};
/// Long enough that only an answer held behind the lock reaches it.
const BOUND: Duration = Duration::from_secs(10);

/// A developer, its lead and another developer, each standing.
fn directory() -> Directory {
    let names = [(ME, "me"), (LEAD, "lead-1"), (OTHER, "other")];
    Directory {
        names: names
            .iter()
            .map(|(id, name)| (id.to_string(), name.to_string()))
            .collect(),
        roles: [(
            "developer".to_owned(),
            [ME, OTHER].map(str::to_owned).into(),
        )]
        .into(),
        aliases: Default::default(),
        former: Default::default(),
        staff: [(ME, "developer"), (LEAD, "team-lead"), (OTHER, "developer")]
            .map(|(member, role)| (member.to_owned(), role.to_owned()))
            .into(),
        ..Directory::default()
    }
}

/// The staff as the test sets it; a read of it can be held until the test lets it go.
struct Fixed {
    reach: Reach,
    gate: Mutex<Option<(SyncSender<()>, Receiver<()>)>>,
}

impl Staff for Fixed {
    fn reach(&self) -> Result<Reach, Refusal> {
        if let Some((entered, release)) =
            self.gate.lock().unwrap_or_else(|e| panic!("{e}")).take()
        {
            entered.send(()).unwrap_or_else(|e| panic!("{e}"));
            release.recv().unwrap_or_else(|e| panic!("{e}"));
        }
        Ok(self.reach.clone())
    }
}

/// The closed tasks each member session owes its answer on, as the test sets them, or the refusal an unreadable
/// store gives.
struct Owes(Mutex<Result<Vec<(&'static str, &'static str)>, &'static str>>);

impl Owes {
    fn set(&self, owed: Result<Vec<(&'static str, &'static str)>, &'static str>) {
        *self.0.lock().unwrap_or_else(|e| panic!("{e}")) = owed;
    }
}

impl Owing for Owes {
    fn learned(&self, member: &str) -> Result<Vec<TaskId>, Refusal> {
        let owed = self.0.lock().unwrap_or_else(|e| panic!("{e}"));
        let owed = owed.as_ref().map_err(|why| Refusal::new(*why))?;
        let mine = owed.iter().filter(|(by, _)| *by == member);
        Ok(mine
            .map(|(_, task)| task.parse().unwrap_or_else(|e| panic!("{e}")))
            .collect())
    }

    fn acts(&self, _: &[OwedAct]) -> Result<Acts, Refusal> {
        Ok(Acts::default())
    }
}

/// Every caller runs as `me`.
pub(crate) struct Me;

impl Identify for Me {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        Ok(Asking {
            name: member_name("me"),
            member: ME.parse().unwrap_or_else(|e| panic!("{e}")),
            session: ME.parse().unwrap_or_else(|e| panic!("{e}")),
        })
    }
}

fn at() -> At {
    "2026-12-17T20:00:00+00:00"
        .parse()
        .unwrap_or_else(|e| panic!("{e}"))
}

fn sent(n: u32, sender: &str, to: &[&str], text: &str) -> Sent {
    Sent {
        id: id(n),
        at: at(),
        sender: sender.to_owned(),
        name: String::new(),
        to: to.iter().map(|to| (*to).to_owned()).collect(),
        address: "developer".to_owned(),
        text: text.to_owned(),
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
    }
}

/// A mailroom whose history holds `messages`, and the answers that read it.
struct Desk {
    _folder: TempDir,
    room: Arc<Room>,
    staff: Arc<Fixed>,
    owing: Arc<Owes>,
    reading: Reading,
}

impl Desk {
    fn new(messages: &[Sent]) -> Desk {
        let folder = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let log: String = messages
            .iter()
            .map(|sent| {
                Record::Sent(sent.clone())
                    .line()
                    .unwrap_or_else(|e| panic!("{e}"))
                    + "\n"
            })
            .collect();
        let history = History {
            tasks: "9a8b7c".into(),
            log: log.into_bytes(),
        };
        let mailroom = Mailroom::start(&folder.path().join("messages"), &history, at())
            .unwrap_or_else(|e| panic!("{e}"));
        let room = Arc::new(Room::of(mailroom));
        let staff = Arc::new(Fixed {
            reach: Reach {
                directory: Arc::new(directory()),
            },
            gate: Mutex::new(None),
        });
        let owing = Arc::new(Owes(Mutex::new(Ok(Vec::new()))));
        let reading = Reading {
            room: Arc::clone(&room),
            staff: staff.clone(),
            owing: owing.clone(),
            deliveries: Arc::new(Deliveries::open(
                folder.path().join(Deliveries::FILE),
                folder.path().join("projects"),
            )),
            files: Files::beside(folder.path()),
            clock: Arc::new(StoppedAt(at().into())),
        };
        Desk {
            _folder: folder,
            room,
            staff,
            owing,
            reading,
        }
    }

    /// The answer to `ask` on route `R`, as the wire carries it.
    fn ask<R: Route>(&self, ask: &R::Ask) -> Result<R::Answer, String>
    where
        R::Ask: Serialize,
        R::Answer: DeserializeOwned,
        Reading: Answer<R>,
    {
        let served = Served::<R, _>::of(self.reading.clone(), Arc::new(Me));
        let ask = to_raw_value(ask).unwrap_or_else(|e| panic!("{e}"));
        match served.handle(&CALLER, R::NAME, &ask) {
            Reply::Answer(answer) => {
                Ok(serde_json::from_str(answer.get()).unwrap_or_else(|e| panic!("{e}")))
            }
            Reply::Refused(reason) => Err(reason),
        }
    }
}

fn ids(received: &[Received]) -> Vec<MessageId> {
    received.iter().map(|r| r.message.envelope.id).collect()
}

#[test]
fn the_inbox_holds_the_caller_s_unread_messages_and_all_of_them_with_its_own() {
    let desk = Desk::new(&[
        sent(1, LEAD, &[ME], "first"),
        sent(2, LEAD, &[OTHER], "not mine"),
        sent(3, ME, &[LEAD], "my answer"),
        sent(4, LEAD, &[ME, OTHER], "both of us"),
    ]);
    let unread = desk
        .ask::<InboxRoute>(&InboxAsk::default())
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(ids(&unread), [id(1), id(4)]);
    let both = &unread[1];
    assert_eq!(
        both.message.envelope.sender,
        Sender::Member(LEAD.parse().unwrap_or_else(|e| panic!("{e}")))
    );
    assert_eq!(both.message.envelope.kind, Sort::Ask);
    assert_eq!(both.message.text, "both of us");
    assert_eq!(both.labels, ["me", "other"]);
    let every = InboxAsk {
        all: true,
        after: None,
    };
    let all = desk
        .ask::<InboxRoute>(&every)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(ids(&all), [id(1), id(3), id(4)]);
    let after = |all: bool| InboxAsk {
        all,
        after: Some(id(1)),
    };
    let unread_after = desk
        .ask::<InboxRoute>(&after(false))
        .unwrap_or_else(|e| panic!("{e}"));
    let all_after = desk
        .ask::<InboxRoute>(&after(true))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        (ids(&unread_after), ids(&all_after)),
        (vec![id(4)], vec![id(3), id(4)])
    );
}

/// Breaks: drop one condition of `FindAsk::describes`; leave the words as they are typed; pop the newest message past
/// the limit; say that there is more at exactly the limit.
#[test]
fn a_search_finds_the_newest_of_the_caller_s_messages_that_meet_every_condition() {
    let late = Sent {
        at: "2026-12-18T09:00:00+00:00"
            .parse()
            .unwrap_or_else(|e| panic!("{e}")),
        ..sent(5, OTHER, &[ME, LEAD], "the shape of the DOOR")
    };
    let desk = Desk::new(&[
        Sent {
            name: "lead-1".to_owned(),
            ..sent(1, LEAD, &[ME], "The Shape\nof the page")
        },
        sent(2, LEAD, &[OTHER], "a shape, not mine"),
        sent(3, ME, &[LEAD], "Read it"),
        sent(4, OTHER, &[ME], "a door"),
        late,
    ]);
    let any = FindAsk {
        words: Vec::new(),
        with: None,
        from: None,
        to: None,
        since: None,
        limit: 20,
    };
    let words = |words: &[&str]| FindAsk {
        words: words.iter().map(|word| (*word).to_owned()).collect(),
        ..any.clone()
    };
    let lead = || Some(member_name("lead-1"));
    let since = |at: &str| FindAsk {
        since: Some(at.parse().unwrap_or_else(|e| panic!("{e}"))),
        ..any.clone()
    };
    for (ask, more, newest) in [
        (any.clone(), false, &[1, 3, 4, 5][..]),
        (words(&["SHAPE"]), false, &[1, 5]),
        (words(&["door", "shape"]), false, &[5]),
        (words(&["window"]), false, &[]),
        (
            FindAsk {
                with: lead(),
                ..any.clone()
            },
            false,
            &[1, 3, 5],
        ),
        (
            FindAsk {
                from: lead(),
                ..any.clone()
            },
            false,
            &[1],
        ),
        (
            FindAsk {
                to: lead(),
                ..any.clone()
            },
            false,
            &[3, 5],
        ),
        (since("2026-12-17T20:00:00Z"), false, &[1, 3, 4, 5]),
        (since("2026-12-18T09:00:00Z"), false, &[5]),
        (
            FindAsk {
                limit: 2,
                ..any.clone()
            },
            true,
            &[4, 5],
        ),
        (
            FindAsk {
                limit: 0,
                ..any.clone()
            },
            true,
            &[],
        ),
        (
            FindAsk {
                limit: 4,
                ..any.clone()
            },
            false,
            &[1, 3, 4, 5],
        ),
    ] {
        let found = desk
            .ask::<FindRoute>(&ask)
            .unwrap_or_else(|e| panic!("{e}"));
        let numbers: Vec<MessageId> =
            found.newest.iter().map(|r| r.message.envelope.id).collect();
        let expected: Vec<MessageId> = newest.iter().copied().map(id).collect();
        assert_eq!((found.more, numbers), (more, expected), "{ask:?}");
    }
    let unread = desk
        .room
        .read(|mailroom| mailroom.inbox(ME).unread().count());
    assert_eq!(unread, 3, "a search marks nothing read");
}

/// The log stands in the order of time but for a message that waited for its place. Break: read on past the moment asked
/// for, or stop at the first message just before it.
#[test]
fn a_search_since_a_moment_ends_at_a_message_an_hour_older() {
    let at = |n: u32, time: &str| Sent {
        at: format!("2026-12-18T{time}:00+00:00")
            .parse()
            .unwrap_or_else(|e| panic!("{e}")),
        ..sent(n, LEAD, &[ME], "a word")
    };
    let ask = FindAsk {
        words: Vec::new(),
        with: None,
        from: None,
        to: None,
        since: Some(
            "2026-12-18T09:00:00Z"
                .parse()
                .unwrap_or_else(|e| panic!("{e}")),
        ),
        limit: 20,
    };
    for (second, newest) in [("08:00", &[1, 3][..]), ("07:59", &[3])] {
        let desk = Desk::new(&[at(1, "09:10"), at(2, second), at(3, "09:20")]);
        let found = desk
            .ask::<FindRoute>(&ask)
            .unwrap_or_else(|e| panic!("{e}"));
        let numbers: Vec<MessageId> =
            found.newest.iter().map(|r| r.message.envelope.id).collect();
        let expected: Vec<MessageId> = newest.iter().copied().map(id).collect();
        assert_eq!((found.more, numbers), (false, expected), "{second}");
    }
}

#[test]
fn a_read_marks_only_the_caller_s_unread_messages_and_the_inbox_then_holds_none_of_them()
{
    let desk = Desk::new(&[
        sent(1, LEAD, &[ME], "one"),
        sent(2, LEAD, &[OTHER], "theirs"),
        sent(3, LEAD, &[ME], "three"),
    ]);
    let marked = desk
        .ask::<ReadRoute>(&vec![id(3), id(2), id(1)])
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(marked, [id(1), id(3)]);
    assert_eq!(
        desk.ask::<InboxRoute>(&InboxAsk::default())
            .unwrap_or_else(|e| panic!("{e}")),
        Vec::new()
    );
    let others = desk
        .room
        .read(|mailroom| mailroom.inbox(OTHER).unread().count());
    assert_eq!(others, 1);
}

#[test]
fn show_finds_the_caller_s_message_and_refuses_another_s_as_a_missing_one() {
    let desk = Desk::new(&[
        sent(1, LEAD, &[ME], "mine"),
        sent(2, LEAD, &[OTHER], "theirs"),
    ]);
    desk.ask::<ReadRoute>(&vec![id(1)])
        .unwrap_or_else(|e| panic!("{e}"));
    let shown = desk
        .ask::<ShowRoute>(&id(1))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(shown.message.text, "mine");
    assert_eq!(
        desk.ask::<ShowRoute>(&id(2)),
        Err("no message M-0002 of yours".to_owned())
    );
    assert_eq!(
        desk.ask::<ShowRoute>(&id(9)),
        Err("no message M-0009 of yours".to_owned())
    );
}

/// Break: show the words as they were sent alone, and a member looks for a file that a person had deleted.
#[test]
fn a_message_from_a_chat_says_which_of_its_files_is_deleted() {
    let folder = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let kept = |bytes: &[u8], name: &str| {
        let files = Files::beside(folder.path());
        let mut incoming = files.receive().unwrap_or_else(|e| panic!("{e}"));
        incoming.write_all(bytes).unwrap_or_else(|e| panic!("{e}"));
        let stored = incoming.keep().unwrap_or_else(|e| panic!("{e}"));
        stored.named(name.to_owned())
    };
    let (stays, goes) = (kept(b"one", "a.log"), kept(b"two!", "b.log"));
    let mut desk = Desk::new(&[Sent {
        files: vec![stays, goes.clone()],
        ..sent(1, "S-0001", &[ME], "Mend it")
    }]);
    desk.reading.files = Files::beside(folder.path());
    let shown = |desk: &Desk| {
        let shown = desk.ask::<ShowRoute>(&id(1));
        shown.unwrap_or_else(|e| panic!("{e}")).message.text
    };
    assert_eq!(shown(&desk), "Mend it");

    let path = desk.reading.files.path(&goes.sum);
    let path = path.unwrap_or_else(|e| panic!("{e}"));
    fs::remove_file(path.expect("it lies there")).unwrap_or_else(|e| panic!("{e}"));
    let told = "Mend it\nfile deleted: a text (b.log, 4 bytes)";
    assert_eq!(shown(&desk), told);
    let inbox = desk
        .ask::<InboxRoute>(&InboxAsk::default())
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(inbox[0].message.text, told);
}

/// The caller's open items are its unread messages, oldest first, a member's, the watcher's and the owner's
/// panel's alike, each sender named as the inbox names it; a message it read, or one to another member, is none, and
/// a read clears the rest. A sender whose logged name is no name goes by its session.
///
/// Break: refuse the queue for one odd name, and every command that reads it is refused.
#[test]
fn the_caller_s_open_items_are_its_unread_messages_from_any_sender() {
    let desk = Desk::new(&[
        Sent {
            name: "lead-1".to_owned(),
            ..sent(1, LEAD, &[ME], "an ask")
        },
        sent(2, WATCHER, &[ME], "a notice"),
        sent(3, &PANEL, &[ME], &format!("from {OWNER}'s panel")),
        sent(4, LEAD, &[OTHER], "not mine"),
        sent(5, LEAD, &[ME], "read already"),
        Sent {
            notice: true,
            ..sent(6, LEAD, &[ME], "a member's notice")
        },
        Sent {
            name: "../lead-1".to_owned(),
            ..sent(7, LEAD, &[ME], "its name is no name")
        },
        sent(8, "nobody at all", &[ME], "its sender is no member"),
    ]);
    desk.ask::<ReadRoute>(&vec![id(5)])
        .unwrap_or_else(|e| panic!("{e}"));
    let open = desk.ask::<OpenRoute>(&()).unwrap_or_else(|e| panic!("{e}"));
    let unread = |n: u32, from: &str, wake: Wake, quiet: bool| Item::Unread {
        id: id(n),
        from: member_name(from),
        at: at(),
        wake,
        quiet,
        landed: None,
    };
    assert_eq!(
        open,
        [
            unread(1, "lead-1", Wake::Now, false),
            unread(2, WATCHER, Wake::Now, false),
            unread(3, &PANEL, Wake::Now, false),
            unread(6, LEAD, Wake::Ride, true),
            unread(7, LEAD, Wake::Now, false),
        ]
    );
    assert_eq!(
        open.iter().map(Item::holds_a_turn).collect::<Vec<_>>(),
        [true, true, true, false, true]
    );
    desk.ask::<ReadRoute>(&vec![id(1), id(2), id(3), id(6), id(7)])
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(desk.ask::<OpenRoute>(&()), Ok(Vec::new()));
}

/// An unread message holds its recipient's step and its turn's end where it asks for something: an ask, the owner's
/// panel, an answer that is no notice, and the watcher's word of the owner's hold. A notice and an offer hold neither.
/// Break: hold on every unread message, and the watcher's notice refuses a step; drop the hold's word from what holds,
/// and a step runs over it.
#[test]
fn an_unread_notice_or_offer_holds_neither_a_step_nor_a_turn() {
    let notice = |n: u32, sender: &str, text: &str| Sent {
        notice: true,
        ..sent(n, sender, &[ME], text)
    };
    let desk = Desk::new(&[
        sent(1, LEAD, &[ME], "an ask"),
        sent(2, &PANEL, &[ME], "the owner's words"),
        Sent {
            answer: true,
            ..sent(3, LEAD, &[ME], "an answer")
        },
        notice(4, WATCHER, HELD.as_str()),
        notice(5, WATCHER, "a check passed"),
        notice(6, LEAD, "main moved"),
        Sent {
            offer: true,
            ..sent(7, LEAD, &[ME], "a free row")
        },
    ]);
    let open = desk.ask::<OpenRoute>(&()).unwrap_or_else(|e| panic!("{e}"));
    let held = |holds: fn(&Item) -> bool| open.iter().map(holds).collect::<Vec<_>>();
    let expected = [true, true, true, true, false, false, false];
    assert_eq!(held(Item::holds_a_step), expected);
    assert_eq!(held(Item::holds_a_turn), expected);
}

/// After its unread messages and asks, the caller's open items name each closed task it owes its answer on,
/// each holding its turn; another member's owed answer is none of its, and a store that does not read refuses the ask with
/// the refusal its read gave. Break: drop the owed answers from `queue.open`, and T-0002 and T-0004 hold nothing.
#[test]
fn the_caller_s_open_items_end_with_the_closed_tasks_it_owes_its_answer_on() {
    let desk = Desk::new(&[sent(1, LEAD, &[ME], "an ask")]);
    desk.owing
        .set(Ok(vec![(ME, "T-0002"), (OTHER, "T-0003"), (ME, "T-0004")]));
    let open = desk.ask::<OpenRoute>(&()).unwrap_or_else(|e| panic!("{e}"));
    let learned = |task: &str| Item::Learned {
        task: task.parse().unwrap_or_else(|e| panic!("{e}")),
    };
    let unread = Item::Unread {
        id: id(1),
        from: member_name(LEAD),
        at: at(),
        wake: Wake::Now,
        quiet: false,
        landed: None,
    };
    assert_eq!(open, [unread, learned("T-0002"), learned("T-0004")]);
    assert!(open.iter().all(Item::holds_a_turn));
    desk.owing.set(Err(
        "the daemon cannot read the staff: /tasks/T-0002/events.jsonl: Permission denied",
    ));
    let refused = desk.ask::<OpenRoute>(&());
    assert!(refused.is_err_and(|why| why.contains("/tasks/T-0002/events.jsonl")));
}

#[test]
fn a_recipient_the_log_names_by_no_session_is_left_out_of_what_the_caller_reads() {
    let desk = Desk::new(&[sent(1, LEAD, &[ME, "dev-1"], "to an old row too")]);
    let unread = desk
        .ask::<InboxRoute>(&InboxAsk::default())
        .unwrap_or_else(|e| panic!("{e}"));
    let envelope = &unread[0].message.envelope;
    assert_eq!(envelope.to, [ME.parse().unwrap_or_else(|e| panic!("{e}"))]);
    assert_eq!(unread[0].labels, ["me"]);
}

/// Rule (a): the staff is read with the mailroom's lock let go, so an append goes through while an inbox reads it.
#[test]
fn an_inbox_reads_the_staff_with_the_mailroom_s_lock_let_go() {
    let desk = Desk::new(&[sent(1, LEAD, &[ME], "one")]);
    let (entered, in_staff) = mpsc::sync_channel(1);
    let (release, released) = mpsc::sync_channel(1);
    *desk.staff.gate.lock().unwrap_or_else(|e| panic!("{e}")) = Some((entered, released));
    let reading = desk.reading.clone();
    let inbox = thread::spawn(move || {
        let served = Served::<InboxRoute, _>::of(reading, Arc::new(Me));
        let ask = to_raw_value(&InboxAsk::default()).unwrap_or_else(|e| panic!("{e}"));
        served.handle(&CALLER, InboxRoute::NAME, &ask)
    });
    in_staff
        .recv_timeout(BOUND)
        .unwrap_or_else(|e| panic!("the inbox never read the staff: {e}"));
    let (appended, done) = mpsc::channel();
    let room = Arc::clone(&desk.room);
    thread::spawn(move || {
        let logged = room.add(vec![Record::Sent(sent(200_000, LEAD, &[ME], "two"))]);
        appended
            .send(logged.map_err(|e| e.to_string()))
            .unwrap_or_else(|e| panic!("{e}"));
    });
    let logged = done.recv_timeout(BOUND).map_err(|e| e.to_string());
    release.send(()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        logged,
        Ok(Ok(())),
        "the append waited on the inbox's staff read"
    );
    let answer = inbox
        .join()
        .unwrap_or_else(|_| panic!("the inbox panicked"));
    let Reply::Answer(answer) = answer else {
        panic!("the inbox refused: {answer:?}")
    };
    let unread: Vec<Received> =
        serde_json::from_str(answer.get()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(ids(&unread), [id(1), id(200_000)]);
}
