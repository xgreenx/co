//! `msg.due` through its handler: every member's due set by id, an ask that waits for the mailroom's next record with
//! its lock let go, and an ask whose time passed answering at once.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicUsize,
            Ordering,
        },
        mpsc::{
            self,
            Receiver,
            Sender,
        },
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    Clock,
    Refusal,
    SystemClock,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route,
    },
};
use co_fixtures::{
    member_name,
    staff::rest,
};
use co_messages::{
    envelope::{
        Due,
        DueAsk,
        DueRoute,
        DueSet,
        OVERDUE,
        Overdue,
        Prompting,
        Seq,
    },
    members::{
        Reach,
        Staff,
    },
    messages::{
        WATCHER,
        mailroom::{
            History,
            Mailroom,
        },
        record::{
            EXCHANGE,
            Read,
            Record,
            Sent,
            Teller,
            Wake,
        },
        room::{
            Part,
            Room,
        },
    },
    msg::{
        asleep::Sleepers,
        due::Ringing,
        held::HaveRows,
    },
};
use co_store::roster::{
    Directory,
    InHand,
};
use jiff::Timestamp;
use serde_json::value::{
    RawValue,
    to_raw_value,
};
use tempfile::TempDir;

use crate::{
    messages::numbered as id,
    resolve::Fixed,
};

const ME: &str = "local_me";
const LEAD: &str = "local_lead";
/// Whose first unread line opens a quiet window.
const MANAGER: &str = "local_manager";
const GONE: &str = "local_gone";
/// Whom a closed task alone names.
const PAST: &str = "local_past";
/// A recipient key from before members had ids.
const LEGACY: &str = "dev-1";
const CALLER: Caller = Caller {
    pid: 4242,
    pid_version: 7,
};
/// Before and after the messages of [`history`] were sent.
const BEFORE: &str = "2026-12-17T19:00:00+00:00";
const AFTER: &str = "2026-12-17T21:00:00+00:00";
/// Far enough ahead that only a record, never the ask's time, answers it.
const LONG: Duration = Duration::from_secs(10);
/// Within this an ask has answered on a loaded machine too, and one that waits out [`LONG`] has not.
const WOKEN: Duration = Duration::from_secs(5);

/// A developer, its lead and the manager, standing; `local_gone` left the staff, and `local_past` never was on it.
fn directory() -> Directory {
    let names = [
        (ME, "me"),
        (LEAD, "lead-1"),
        (MANAGER, "manager-1"),
        (PAST, "me"),
    ];
    Directory {
        names: names
            .iter()
            .map(|(id, name)| (id.to_string(), name.to_string()))
            .collect(),
        roles: [("developer", ME), ("team-lead", LEAD), ("manager", MANAGER)]
            .map(|(role, member)| (role.to_owned(), [member.to_owned()].into()))
            .into(),
        aliases: Default::default(),
        former: Default::default(),
        staff: [(ME, "developer"), (LEAD, "team-lead"), (MANAGER, "manager")]
            .map(|(member, role)| (member.to_owned(), role.to_owned()))
            .into(),
        ..Directory::default()
    }
}

/// The system's clock, which says when an ask first reads it.
struct Told(Mutex<Option<Sender<()>>>);

impl Clock for Told {
    fn now(&self) -> Timestamp {
        if let Some(told) = self.0.lock().unwrap_or_else(|e| panic!("{e}")).take() {
            let _ = told.send(());
        }
        SystemClock.now()
    }
}

fn at() -> At {
    "2026-12-17T20:00:00+00:00"
        .parse()
        .unwrap_or_else(|e| panic!("{e}"))
}

fn sent(n: u32, sender: &str, to: &str) -> Sent {
    Sent {
        id: id(n),
        at: at(),
        sender: sender.to_owned(),
        name: String::new(),
        to: vec![to.to_owned()],
        address: "developer".to_owned(),
        text: format!("message {n}"),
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

fn prompting(n: u32, summons: bool) -> Prompting {
    Prompting { id: id(n), summons }
}

/// The lead's ask and answer to me, my notice to the lead, and messages to a member gone and to a legacy key.
fn history() -> Vec<Sent> {
    let ask = sent(1, LEAD, ME);
    let notice = Sent {
        notice: true,
        ..sent(2, ME, LEAD)
    };
    let answer = Sent {
        answer: true,
        reply: Some(id(9)),
        ..sent(3, LEAD, ME)
    };
    vec![
        ask,
        notice,
        answer,
        sent(4, LEAD, GONE),
        sent(5, LEAD, LEGACY),
    ]
}

/// An ask as its peer sends it.
trait Ask {
    /// The handler's answer to `ask`, through JSON as the socket carries it.
    fn served(&self, ask: &DueAsk) -> DueSet;
}

impl Ask for Ringing {
    fn served(&self, ask: &DueAsk) -> DueSet {
        let ask = to_raw_value(ask).unwrap_or_else(|e| panic!("{e}"));
        match self.handle(&CALLER, DueRoute::NAME, &ask) {
            Reply::Answer(answer) => {
                serde_json::from_str(answer.get()).unwrap_or_else(|e| panic!("{e}"))
            }
            Reply::Refused(reason) => panic!("refused: {reason}"),
        }
    }
}

/// Those with a row in work; none where the plans do not read.
struct Rows(Option<&'static [&'static str]>);

impl HaveRows for Rows {
    fn with_rows(&self) -> Result<BTreeSet<String>, Refusal> {
        panic!(
            "a ring asks for the rows in work, not for those that a plan means for a member"
        )
    }

    fn in_hand(&self) -> Result<BTreeMap<String, InHand>, Refusal> {
        let rows = self
            .0
            .ok_or_else(|| Refusal::new("the plan does not read"))?;
        let writes = |member: &&str| {
            let hand = InHand {
                rows: vec!["T-0001/Menu".parse().unwrap_or_else(|e| panic!("{e}"))],
                ..InHand::default()
            };
            ((*member).to_owned(), hand)
        };
        Ok(rows.iter().map(writes).collect())
    }
}

/// Nobody has a row in work, and each reading of the plans counts.
struct Counted(Arc<AtomicUsize>);

impl HaveRows for Counted {
    fn with_rows(&self) -> Result<BTreeSet<String>, Refusal> {
        Rows(None).with_rows()
    }

    fn in_hand(&self) -> Result<BTreeMap<String, InHand>, Refusal> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(BTreeMap::new())
    }
}

/// A mailroom whose history holds [`history`], and the `msg.due` handler over it.
struct Desk {
    _folder: TempDir,
    room: Arc<Room>,
    ringing: Arc<Ringing>,
    asked: Receiver<()>,
}

impl Desk {
    fn new() -> Desk {
        Desk::of(history())
    }

    /// A mailroom whose history holds `lines`.
    fn of(lines: Vec<Sent>) -> Desk {
        Desk::with(lines, directory(), Rows(Some(&[])))
    }

    /// The desk whose developer and lead rest since `since`, and of whom `rows` have one in work.
    fn resting(rows: impl HaveRows + 'static, since: &str) -> Desk {
        let rest = |member: &str| (member.to_owned(), rest(member, since));
        let directory = Directory {
            rests: [rest(ME), rest(LEAD)].into(),
            ..directory()
        };
        Desk::with(history(), directory, rows)
    }

    /// What is due now, by the member's name, and whose notice is overdue.
    fn now(&self) -> (Vec<String>, Vec<String>) {
        let answer = self.ringing.served(&DueAsk {
            after: Seq::default(),
            served: 0,
            until: SystemClock.now() + LONG,
        });
        (
            answer.due.iter().map(|due| due.name.to_string()).collect(),
            answer
                .overdue
                .iter()
                .map(|one| one.name.to_string())
                .collect(),
        )
    }

    /// A mailroom whose history holds `lines`, among the members of `directory`, of whom `rows` have one in work.
    fn with(
        lines: Vec<Sent>,
        directory: Directory,
        rows: impl HaveRows + 'static,
    ) -> Desk {
        let folder = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let log: String = lines
            .into_iter()
            .map(|sent| {
                Record::Sent(sent).line().unwrap_or_else(|e| panic!("{e}")) + "\n"
            })
            .collect();
        let history = History {
            tasks: "9a8b7c".into(),
            log: log.into_bytes(),
        };
        let mailroom = Mailroom::start(&folder.path().join("messages"), &history, at())
            .unwrap_or_else(|e| panic!("{e}"));
        let room = Arc::new(Room::of(mailroom));
        let (told, asked) = mpsc::channel();
        let ringing = Arc::new(Ringing {
            room: Arc::clone(&room),
            staff: Arc::new(Fixed(Reach {
                directory: Arc::new(directory),
            })),
            sleepers: Sleepers::of(Arc::clone(&room), Arc::new(rows)),
            clock: Arc::new(Told(Mutex::new(Some(told)))),
        });
        Desk {
            _folder: folder,
            room,
            ringing,
            asked,
        }
    }

    fn seq(&self) -> Seq {
        self.room.read(Mailroom::seq)
    }

    /// `ask` as the wire carries it, on a thread, once the handler read its clock.
    fn aside(&self, ask: DueAsk) -> Receiver<DueSet> {
        let (answered, answer) = mpsc::channel();
        let ringing = Arc::clone(&self.ringing);
        thread::spawn(move || {
            let _ = answered.send(ringing.served(&ask));
        });
        self.asked
            .recv_timeout(LONG)
            .unwrap_or_else(|e| panic!("{e}"));
        answer
    }
}

/// The messages kept under `session` that a ring is due for, the session labelled `name`.
fn due(session: &str, name: &str, ids: Vec<Prompting>) -> Due {
    Due {
        name: member_name(name),
        session: session.parse().unwrap_or_else(|e| panic!("{e}")),
        ids,
    }
}

/// The notices kept under `session` that lay unread too long, the session labelled `name`.
fn overdue(session: &str, name: &str, ids: &[u32]) -> Overdue {
    Overdue {
        name: member_name(name),
        session: session.parse().unwrap_or_else(|e| panic!("{e}")),
        ids: ids.iter().copied().map(id).collect(),
    }
}

#[test]
fn an_ask_behind_the_log_answers_every_member_s_due_set_by_name_at_once() {
    let desk = Desk::new();
    let started = Instant::now();
    let answer = desk.ringing.served(&DueAsk {
        after: Seq::default(),
        served: 0,
        until: SystemClock.now() + LONG,
    });
    assert!(started.elapsed() < WOKEN, "{:?}", started.elapsed());
    assert_eq!(
        answer,
        DueSet {
            seq: desk.seq(),
            served: 0,
            due: vec![
                due(GONE, GONE, vec![prompting(4, true)]),
                due(ME, "me", vec![prompting(1, true), prompting(3, false)]),
            ],
            overdue: vec![overdue(LEAD, "lead-1", &[2])],
            opens: None,
        }
    );
}

/// Breaks: ring for a member at rest, by an ask or by an old notice, also for one with a row, which waits; or leave one at rest
/// without its ring while nobody can tell what it has in hand.
#[test]
fn a_member_that_sleeps_is_due_nothing_and_its_row_waits() {
    let both = |due: &[&str], overdue: &[&str]| {
        let owned = |names: &[&str]| names.iter().map(|n| n.to_string()).collect();
        (owned(due), owned(overdue))
    };
    let of = |rows| Desk::resting(Rows(rows), BEFORE).now();
    assert_eq!(of(Some(&[])), both(&[GONE], &[]));
    assert_eq!(of(Some(&[ME])), both(&[GONE], &[]));
    assert_eq!(of(None), both(&[GONE, "me"], &["lead-1"]));
}

/// Breaks: let a member at rest sleep with an ask that it read and has not answered, such as a review; or with one that was
/// sent before its rest, whose sender nobody told that it waits.
#[test]
fn a_member_at_rest_is_awake_until_it_answered_the_ask_in_its_hands() {
    let add = |desk: &Desk, record: Record| {
        desk.room
            .add(vec![record])
            .unwrap_or_else(|e| panic!("{e}"));
    };
    let asked = |since| {
        let desk = Desk::resting(Rows(Some(&[])), since);
        add(&desk, Record::Sent(sent(200_000, LEAD, ME)));
        desk
    };
    let before = asked(AFTER).now().0;
    assert_eq!(before, [GONE, "me"], "the ask came before the rest");
    let desk = asked(BEFORE);
    assert_eq!(desk.now().0, [GONE], "it has not read the ask");
    let read = Read {
        id: id(200_000),
        reader: ME.to_owned(),
        at: at(),
    };
    add(&desk, Record::Read(read));
    assert_eq!(desk.now().0, [GONE, "me"], "it owes an answer");
}

/// Those of [`directory`], of whom some hold a lent conversation.
struct Lends(BTreeMap<String, At>);

impl Staff for Lends {
    fn reach(&self) -> Result<Reach, Refusal> {
        Ok(Reach {
            directory: Arc::new(directory()),
        })
    }

    fn lent(&self) -> Result<BTreeMap<String, At>, Refusal> {
        Ok(self.0.clone())
    }
}

/// Breaks: ring a chat with a lent conversation for a message or an old notice of its member's own, and the ringer counts them as
/// heard once that one is back; keep from it what the lent one is asked; or look again only at the next record.
#[test]
fn a_lent_chat_is_due_what_it_is_asked_alone() {
    let asks = Sent {
        teller: Some(Teller {
            duty: EXCHANGE.to_owned(),
            of: None,
        }),
        ..sent(1, WATCHER, ME)
    };
    let notice = Sent {
        notice: true,
        ..sent(3, LEAD, ME)
    };
    let desk = Desk::of(vec![asks, sent(2, LEAD, ME), notice]);
    let served = |lent: &[&str]| {
        let lent = lent.iter().map(|one| ((*one).to_owned(), at()));
        let ringing = Ringing {
            staff: Arc::new(Lends(lent.collect())),
            ..(*desk.ringing).clone()
        };
        let answer = ringing.served(&DueAsk {
            after: Seq::default(),
            served: 0,
            until: SystemClock.now() + LONG,
        });
        let ids = answer.due.iter().flat_map(|due| &due.ids);
        let ids: Vec<_> = ids.map(|one| one.id).collect();
        let looks = answer
            .opens
            .is_some_and(|at| at <= SystemClock.now() + LONG);
        (ids, answer.overdue.len(), looks)
    };
    assert_eq!(served(&[ME]), (vec![id(1)], 0, true));
    assert_eq!(served(&[]), (vec![id(1), id(2)], 1, false));
}

/// Breaks: read the plans at each look, though nothing moved; or keep what was read past a move of the store or of the log.
#[test]
fn two_looks_with_nothing_moved_between_them_read_the_plans_once() {
    let reads = Arc::new(AtomicUsize::new(0));
    let desk = Desk::resting(Counted(Arc::clone(&reads)), BEFORE);
    let after_look = || {
        desk.now();
        reads.load(Ordering::SeqCst)
    };
    assert_eq!([after_look(), after_look()], [1, 1]);
    desk.room.moved(Part::Store);
    assert_eq!([after_look(), after_look()], [2, 2]);
    desk.room
        .add(vec![Record::Sent(sent(200_000, LEAD, ME))])
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!([after_look(), after_look()], [3, 3]);
}

/// Breaks: give the ringer a member that only a closed task names, with its asks or its old notices.
#[test]
fn a_member_that_only_a_closed_task_names_is_due_nothing() {
    let notice = Sent {
        notice: true,
        ..sent(2, LEAD, PAST)
    };
    let desk = Desk::of(vec![sent(1, LEAD, PAST), notice, sent(3, LEAD, ME)]);
    let answer = desk.ringing.served(&DueAsk {
        after: Seq::default(),
        served: 0,
        until: SystemClock.now() + LONG,
    });
    assert_eq!(answer.due, [due(ME, "me", vec![prompting(3, true)])]);
    assert_eq!(answer.overdue, []);
}

#[test]
fn a_record_wakes_an_ask_waiting_for_it() {
    let desk = Desk::new();
    let seq = desk.seq();
    let answer = desk.aside(DueAsk {
        after: seq,
        served: 0,
        until: SystemClock.now() + LONG,
    });
    let appended = Instant::now();
    desk.room
        .add(vec![Record::Sent(sent(200_000, ME, LEAD))])
        .unwrap_or_else(|e| panic!("{e}"));
    let answer = answer.recv_timeout(LONG).unwrap_or_else(|e| panic!("{e}"));
    assert!(appended.elapsed() < WOKEN, "{:?}", appended.elapsed());
    assert_eq!(answer.seq, Seq(seq.0 + 1));
    assert_eq!(
        answer.due,
        vec![
            due(GONE, GONE, vec![prompting(4, true)]),
            due(LEAD, "lead-1", vec![prompting(200_000, true)]),
            due(ME, "me", vec![prompting(1, true), prompting(3, false)]),
        ]
    );
}

#[test]
fn a_read_mark_alone_wakes_an_ask_and_leaves_the_message_due_no_more() {
    let desk = Desk::new();
    let seq = desk.seq();
    let answer = desk.aside(DueAsk {
        after: seq,
        served: 0,
        until: SystemClock.now() + LONG,
    });
    let marked = Instant::now();
    desk.room
        .mark_read(ME, &[id(1), id(3)], at())
        .unwrap_or_else(|e| panic!("{e}"));
    let answer = answer.recv_timeout(LONG).unwrap_or_else(|e| panic!("{e}"));
    assert!(marked.elapsed() < WOKEN, "{:?}", marked.elapsed());
    assert!(answer.seq > seq);
    assert_eq!(answer.due, vec![due(GONE, GONE, vec![prompting(4, true)])]);
}

/// A member's normal turn end, as its Stop hook counts it, wakes a waiting ask with the mailroom unchanged: the ringer
/// learns that the plan answers again.
#[test]
fn a_turn_end_alone_wakes_an_ask_with_the_count_of_turn_ends() {
    let desk = Desk::new();
    let seq = desk.seq();
    let before = desk.room.served();
    let answer = desk.aside(DueAsk {
        after: seq,
        served: before,
        until: SystemClock.now() + LONG,
    });
    let asked = Instant::now();
    desk.room.serve();
    let answer = answer.recv_timeout(LONG).unwrap_or_else(|e| panic!("{e}"));
    assert!(asked.elapsed() < WOKEN, "{:?}", asked.elapsed());
    assert_eq!((answer.seq, answer.served), (seq, before + 1));
}

#[test]
fn an_ask_whose_time_passed_answers_at_once_however_far_its_after() {
    let desk = Desk::new();
    let started = Instant::now();
    let answer = desk.ringing.served(&DueAsk {
        after: Seq(desk.seq().0 + 100),
        served: 0,
        until: SystemClock.now() - Duration::from_millis(1),
    });
    assert!(started.elapsed() < WOKEN, "{:?}", started.elapsed());
    assert_eq!(answer.seq, desk.seq());
    assert_eq!(answer.due.len(), 2);
}

#[test]
fn with_nothing_new_an_ask_answers_at_its_time_and_not_before() {
    let desk = Desk::new();
    let seq = desk.seq();
    let wait = Duration::from_millis(300);
    let asked = Instant::now();
    let answer = desk.aside(DueAsk {
        after: seq,
        served: 0,
        until: SystemClock.now() + wait,
    });
    let answer = answer.recv_timeout(LONG).unwrap_or_else(|e| panic!("{e}"));
    let took = asked.elapsed();
    assert!(
        took >= wait - Duration::from_millis(20) && took < wait + WOKEN,
        "{took:?}"
    );
    assert_eq!(answer.seq, seq);
}

/// A manager's lines are due once the first one's quiet window ends; until then the answer says when it does. A
/// developer has no window, so the same line is due at once.
#[test]
fn a_manager_is_due_only_once_its_window_ends_and_a_developer_at_once() {
    let window = Duration::from_secs(300);
    let lines = |first: At| {
        vec![
            Sent {
                at: first,
                ..sent(1, LEAD, MANAGER)
            },
            Sent {
                at: first + Duration::from_secs(10),
                ..sent(2, LEAD, MANAGER)
            },
        ]
    };
    let now = || {
        At::exact(
            Timestamp::from_second(SystemClock.now().as_second())
                .unwrap_or_else(|e| panic!("{e}")),
        )
    };
    let ask = |desk: &Desk| {
        desk.ringing.served(&DueAsk {
            after: desk.seq(),
            served: 0,
            until: SystemClock.now(),
        })
    };

    let first = now() - Duration::from_secs(20);
    let open = Desk::of(lines(first));
    let answer = ask(&open);
    assert_eq!(answer.due, []);
    assert_eq!(answer.opens, Some(Timestamp::from(first + window)));

    let closed = Desk::of(lines(now() - window - Duration::from_secs(1)));
    let answer = ask(&closed);
    assert_eq!(
        answer.due,
        [due(
            MANAGER,
            "manager-1",
            vec![prompting(1, true), prompting(2, true)]
        )]
    );
    assert_eq!(answer.opens, None);

    let developer = Desk::of(vec![Sent {
        at: first,
        ..sent(1, LEAD, ME)
    }]);
    let answer = ask(&developer);
    assert_eq!(answer.due, [due(ME, "me", vec![prompting(1, true)])]);
    assert_eq!(answer.opens, None);
}

/// A notice is overdue once it lay unread for [`OVERDUE`], and the ringer asks again at that moment; a read one never is.
/// What the watcher sends by itself never is either.
/// Breaks: name it at once; tell no moment; go by what was sent; or take the watcher's.
#[test]
fn a_notice_is_overdue_after_its_time_unread() {
    let second = SystemClock.now().as_second();
    let now = At::exact(Timestamp::from_second(second).unwrap_or_else(|e| panic!("{e}")));
    let notice = |n: u32, at: At| Sent {
        at,
        notice: true,
        ..sent(n, ME, LEAD)
    };
    let (old, new) = (
        now - OVERDUE - Duration::from_secs(1),
        now - Duration::from_secs(20),
    );
    let watchers = Sent {
        sender: WATCHER.to_owned(),
        wake: Some(Wake::Ride),
        ..notice(3, old)
    };
    let desk = Desk::of(vec![notice(1, old), notice(2, new), watchers]);
    let ask = || {
        desk.ringing.served(&DueAsk {
            after: desk.seq(),
            served: 0,
            until: SystemClock.now(),
        })
    };
    let answer = ask();
    assert_eq!(
        (answer.due, answer.overdue),
        (vec![], vec![overdue(LEAD, "lead-1", &[1])])
    );
    assert_eq!(answer.opens, Some(Timestamp::from(new + OVERDUE)));
    desk.room
        .mark_read(LEAD, &[id(1)], now)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(ask().overdue, []);
}

#[test]
fn an_ask_that_is_no_due_ask_is_refused() {
    let desk = Desk::new();
    let reply = desk.ringing.handle(&CALLER, DueRoute::NAME, RawValue::NULL);
    assert!(
        matches!(reply, Reply::Refused(reason) if reason.starts_with("no msg.due ask"))
    );
}
