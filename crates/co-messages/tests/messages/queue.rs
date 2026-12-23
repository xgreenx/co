//! Each member's queue of asks: a message to it that owes an answer waits there from the genesis line on,
//! until the member answers it, hands it on or parks it until an event; and the member a role's message goes to.

use std::time::Duration;

use co_core::At;
use co_messages::messages::WATCHER;
use co_messages::messages::inbox::Inbox;
use co_messages::messages::mailroom::{History, Mailroom};
use co_messages::messages::record::{MessageId, Parked, Read, Record, Sent, Until};
use co_messages::messages::room::Room;
use tempfile::TempDir;

const DEV: &str = "local_dev";
const LEAD: &str = "local_lead";
const ARCH: &str = "local_arch";
const PR: &str = "https://github.com/o/r/pull/7";

/// A moment `s` seconds after 16:00.
fn at(s: u64) -> At {
    let start: At = "2026-12-17T16:00:00+00:00".parse().expect("a moment");
    start + Duration::from_secs(s)
}

/// Ids in the daemon's range, as the mailroom appends them.
fn id(n: u32) -> MessageId {
    format!("M-{}", 200_000 + n).parse().expect("an id")
}

/// Message `n` from `sender` to `to`, asking.
fn sent(n: u32, sender: &str, to: &[&str]) -> Sent {
    Sent {
        id: id(n),
        at: at(u64::from(n)),
        sender: sender.into(),
        name: sender.into(),
        to: to.iter().map(|t| t.to_string()).collect(),
        address: to[0].into(),
        text: "Which base?".into(),
        meeting: None,
        notice: false,
        no_deadline: false,
        answer: false,
        reply: None,
        asks_back: false,
        moved_from: None,
        follows: None,
        offer: false,
        wake: None,
    }
}

/// Message `n` that answers `asked`, from its first recipient, as `co msg send <its sender> --re` writes it.
fn answer(n: u32, asked: &Sent) -> Sent {
    Sent {
        answer: true,
        reply: Some(asked.id),
        ..sent(n, &asked.to[0], &[&asked.sender])
    }
}

fn read(n: u32, reader: &str) -> Record {
    Record::Read(Read {
        id: id(n),
        reader: reader.into(),
        at: at(1000),
    })
}

fn park(n: u32, by: &str, until: Until) -> Record {
    Record::Parked(Parked {
        id: id(n),
        by: by.into(),
        at: at(500),
        until,
        reason: "Waits on the base.".into(),
    })
}

/// A mailroom started from a history of `before`, with `after` appended past its genesis line.
fn started(before: &[Record], after: &[Record]) -> (TempDir, Room) {
    let log: String = before.iter().map(|r| r.line().expect("a line") + "\n").collect();
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("messages");
    let history = History {
        tasks: "9a8b7c".into(),
        log: log.into_bytes(),
    };
    let room = Room::of(Mailroom::start(&path, &history, at(0)).expect("a start"));
    room.add(after.to_vec()).expect("an append");
    (folder, room)
}

/// What a test reads of a room, each as the daemon's answers read it.
trait Look {
    /// The room over the same log, opened again from `folder`.
    fn reopened(folder: &TempDir) -> Self;
    /// The ids of the asks in `member`'s queue at `now`.
    fn queue(&self, member: &str, now: At) -> Vec<MessageId>;
    fn inbox(&self, member: &str) -> Inbox;
    fn dispatch<'a>(&self, members: &[&'a str], spare: &[&'a str], now: At) -> Option<&'a str>;
}

impl Look for Room {
    fn reopened(folder: &TempDir) -> Room {
        Room::of(Mailroom::open(&folder.path().join("messages")).expect("a reopen"))
    }

    fn queue(&self, member: &str, now: At) -> Vec<MessageId> {
        self.read(|mailroom| mailroom.inbox(member).queue(now).map(|m| m.id).collect())
    }

    fn inbox(&self, member: &str) -> Inbox {
        self.read(|mailroom| mailroom.inbox(member).clone())
    }

    fn dispatch<'a>(&self, members: &[&'a str], spare: &[&'a str], now: At) -> Option<&'a str> {
        self.read(|mailroom| mailroom.dispatch(members, spare, now))
    }
}

#[test]
fn a_message_that_owes_an_answer_asks_from_the_genesis_line_on_and_one_before_it_asks_nothing() {
    let old = Record::Sent(sent(1, LEAD, &[DEV]));
    let (_folder, room) = started(&[old], &[Record::Sent(sent(2, LEAD, &[DEV, ARCH]))]);
    assert_eq!(room.queue(DEV, at(10)), [id(2)]);
    assert_eq!(room.queue(ARCH, at(10)), [id(2)]);
    assert_eq!(room.queue(LEAD, at(10)), [], "a sender's own message asks it nothing");
    assert_eq!(
        room.inbox(DEV).unread().count(),
        2,
        "the history's message is still unread"
    );
}

#[test]
fn a_notice_an_offer_a_meetings_message_an_answer_and_the_watchers_message_ask_nothing() {
    let meeting = "G-0001".parse().expect("a meeting id");
    let (_folder, room) = started(
        &[],
        &[
            Record::Sent(Sent {
                notice: true,
                ..sent(1, LEAD, &[DEV])
            }),
            Record::Sent(Sent {
                offer: true,
                ..sent(2, LEAD, &[DEV])
            }),
            Record::Sent(Sent {
                meeting: Some(meeting),
                ..sent(3, LEAD, &[DEV])
            }),
            Record::Sent(answer(4, &sent(9, DEV, &[LEAD]))),
            Record::Sent(sent(5, WATCHER, &[DEV])),
            Record::Sent(sent(6, DEV, &[DEV])),
            Record::Sent(sent(7, ARCH, &[DEV])),
        ],
    );
    assert_eq!(room.queue(DEV, at(10)), [id(7)]);
}

#[test]
fn an_answer_resolves_the_one_ask_it_names_and_a_message_naming_none_resolves_nothing() {
    let first = sent(1, LEAD, &[DEV]);
    let second = sent(2, LEAD, &[DEV]);
    let (_folder, room) = started(
        &[],
        &[
            Record::Sent(first.clone()),
            Record::Sent(second),
            Record::Sent(sent(3, DEV, &[LEAD])),
            Record::Sent(answer(4, &first)),
        ],
    );
    assert_eq!(room.queue(DEV, at(10)), [id(2)]);
    assert_eq!(
        room.queue(LEAD, at(10)),
        [id(3)],
        "the plain message asks the lead, the answer does not"
    );
}

#[test]
fn a_hand_resolves_the_ask_for_its_member_and_asks_the_member_it_goes_to() {
    let asked = sent(1, LEAD, &[DEV]);
    let hand = Sent {
        reply: Some(asked.id),
        ..sent(2, DEV, &[ARCH])
    };
    let (_folder, room) = started(&[], &[Record::Sent(asked), Record::Sent(hand)]);
    assert_eq!(room.queue(DEV, at(10)), []);
    assert_eq!(room.queue(ARCH, at(10)), [id(2)]);
}

#[test]
fn a_park_until_a_message_answered_already_leaves_the_ask_in_the_queue() {
    let mine = sent(2, DEV, &[ARCH]);
    let (_folder, room) = started(
        &[],
        &[
            Record::Sent(sent(1, LEAD, &[DEV])),
            Record::Sent(mine.clone()),
            Record::Sent(answer(3, &mine)),
            park(1, DEV, Until::Answer(id(2))),
        ],
    );
    assert!(room.read(|mailroom| mailroom.answered(id(2))));
    assert_eq!(room.queue(DEV, at(10)), [id(1)]);
    let (_folder, room) = started(
        &[Record::Sent(mine.clone()), Record::Sent(answer(3, &mine))],
        &[Record::Sent(sent(4, LEAD, &[DEV])), park(4, DEV, Until::Answer(id(2)))],
    );
    assert!(
        room.read(|mailroom| mailroom.answered(id(2))),
        "answered in the history"
    );
    assert_eq!(room.queue(DEV, at(10)), [id(4)]);
}

/// Break: keep the settle in memory alone, and a restarted daemon parks the ask again until GitHub tells it anew.
#[test]
fn an_ask_parked_until_a_pull_request_returns_once_its_settle_is_logged_and_stays_back_after_a_reopen() {
    let pr = PR.parse().expect("a pull request");
    let (folder, room) = started(
        &[],
        &[
            Record::Sent(sent(1, LEAD, &[DEV])),
            park(1, DEV, Until::Settled(PR.parse().expect("a pull request"))),
        ],
    );
    assert!(room.read(|mailroom| mailroom.waits_on(&pr)));
    let other = "https://github.com/o/r/pull/8".parse().expect("a pull request");
    assert!(
        !room.settle(&other, at(5), None).expect("a settle"),
        "no ask waits on 8"
    );
    assert_eq!(room.queue(DEV, at(10)), []);
    assert_eq!(
        room.inbox(DEV).ask(id(1)).map(|m| m.id),
        Some(id(1)),
        "parked, it is still the member's ask"
    );
    assert!(room.settle(&pr, at(5), None).expect("a settle"));
    assert_eq!(room.queue(DEV, at(10)), [id(1)]);
    assert!(!room.read(|mailroom| mailroom.waits_on(&pr)));
    assert!(
        !room.settle(&pr, at(6), None).expect("a settle"),
        "a second settle logs nothing"
    );
    let reopened = Room::reopened(&folder);
    assert_eq!(reopened.queue(DEV, at(10)), [id(1)], "the settle is in the log");
    assert!(!reopened.read(|mailroom| mailroom.waits_on(&pr)));
}

#[test]
fn a_park_again_waits_for_its_own_event_alone() {
    let mine = sent(2, DEV, &[ARCH]);
    let (_folder, room) = started(
        &[],
        &[
            Record::Sent(sent(1, LEAD, &[DEV])),
            Record::Sent(mine.clone()),
            park(1, DEV, Until::Answer(id(2))),
            park(1, DEV, Until::Time(at(600))),
            Record::Sent(answer(3, &mine)),
        ],
    );
    assert_eq!(room.queue(DEV, at(10)), []);
    assert_eq!(room.queue(DEV, at(600)), [id(1)]);
}

#[test]
fn a_park_by_another_member_or_of_no_ask_changes_nothing() {
    let (_folder, room) = started(
        &[],
        &[
            Record::Sent(sent(1, LEAD, &[DEV])),
            park(1, ARCH, Until::Time(at(600))),
            park(9, DEV, Until::Time(at(600))),
        ],
    );
    assert_eq!(room.queue(DEV, at(10)), [id(1)]);
}

#[test]
fn a_roles_message_goes_to_a_free_member_else_the_least_loaded_else_the_oldest_last_message() {
    let (_folder, room) = started(
        &[],
        &[
            Record::Sent(sent(1, LEAD, &["dev_1"])),
            Record::Sent(sent(2, LEAD, &["dev_1"])),
            Record::Sent(sent(3, LEAD, &["dev_2"])),
            Record::Sent(sent(4, LEAD, &["dev_3"])),
            Record::Sent(Sent {
                notice: true,
                ..sent(5, LEAD, &["dev_4"])
            }),
        ],
    );
    let now = at(10);
    assert_eq!(
        room.dispatch(&["dev_1", "dev_2", "dev_4"], &[], now),
        Some("dev_4"),
        "a riding notice is no work"
    );
    assert_eq!(
        room.dispatch(&["dev_1", "dev_3"], &[], now),
        Some("dev_3"),
        "the least loaded"
    );
    assert_eq!(
        room.dispatch(&["dev_3", "dev_2"], &[], now),
        Some("dev_2"),
        "a tie goes to the oldest last message"
    );
    assert_eq!(room.dispatch(&[], &[], now), None);
}

/// A Python message imported after a daemon one is logged later and holds the lower id.
#[test]
fn a_tie_goes_to_the_member_whose_last_message_was_logged_first_whatever_its_id() {
    let (_folder, room) = started(
        &[],
        &[
            Record::Sent(sent(200_001, LEAD, &["dev_1"])),
            Record::Sent(sent(75_600, LEAD, &["dev_2"])),
        ],
    );
    assert_eq!(room.dispatch(&["dev_2", "dev_1"], &[], at(10)), Some("dev_1"));
    assert_eq!(room.dispatch(&["dev_1", "dev_2"], &[], at(10)), Some("dev_1"));
}

#[test]
fn a_read_ask_in_the_queue_is_work_and_a_parked_one_is_none() {
    let (_folder, room) = started(
        &[],
        &[
            Record::Sent(sent(1, LEAD, &["dev_1"])),
            read(1, "dev_1"),
            Record::Sent(sent(2, LEAD, &["dev_2"])),
            read(2, "dev_2"),
            park(2, "dev_2", Until::Time(at(600))),
            Record::Sent(Sent {
                notice: true,
                ..sent(3, LEAD, &["dev_3"])
            }),
            Record::Sent(sent(4, LEAD, &["dev_4"])),
        ],
    );
    assert_eq!(room.inbox("dev_1").load(at(10)), 1);
    assert_eq!(
        room.inbox("dev_4").load(at(10)),
        1,
        "an unread ask is one piece of work"
    );
    assert_eq!(room.inbox("dev_2").load(at(10)), 0);
    assert_eq!(room.inbox("dev_2").load(at(600)), 1, "back from its park");
    assert_eq!(room.dispatch(&["dev_1", "dev_3"], &[], at(10)), Some("dev_3"));
}

#[test]
fn a_free_spare_stands_in_only_when_no_member_is_free() {
    let to_perf_2 = sent(3, LEAD, &["perf_2"]);
    let to_perf_3 = sent(5, LEAD, &["perf_3"]);
    let (_folder, room) = started(
        &[],
        &[
            Record::Sent(sent(1, LEAD, &["rev_1"])),
            Record::Sent(sent(2, LEAD, &["perf_1"])),
            Record::Sent(to_perf_2.clone()),
            read(3, "perf_2"),
            Record::Sent(answer(4, &to_perf_2)),
            Record::Sent(to_perf_3.clone()),
            read(5, "perf_3"),
            Record::Sent(answer(6, &to_perf_3)),
        ],
    );
    let now = at(10);
    assert_eq!(
        room.dispatch(&["rev_1"], &["perf_1", "perf_3", "perf_2"], now),
        Some("perf_2"),
        "the free spare with the oldest last message"
    );
    assert_eq!(room.dispatch(&["rev_1", "rev_2"], &["perf_2"], now), Some("rev_2"));
    assert_eq!(
        room.dispatch(&["rev_1"], &["perf_1"], now),
        Some("rev_1"),
        "a busy spare stands in for no one"
    );
}

#[test]
fn a_queue_reads_the_same_after_a_reopen() {
    let mine = sent(2, DEV, &[ARCH]);
    let records = [
        Record::Sent(sent(1, LEAD, &[DEV])),
        Record::Sent(mine.clone()),
        park(1, DEV, Until::Answer(id(2))),
        Record::Sent(sent(3, LEAD, &[DEV])),
        read(3, DEV),
        park(3, DEV, Until::Time(at(600))),
        Record::Sent(answer(4, &mine)),
    ];
    let (folder, room) = started(&[Record::Sent(sent(9, LEAD, &[DEV]))], &records);
    let reopened = Room::reopened(&folder);
    for now in [at(10), at(600)] {
        assert_eq!(reopened.queue(DEV, now), room.queue(DEV, now));
    }
    assert_eq!(reopened.queue(DEV, at(600)), [id(1), id(3)]);
    assert_eq!(reopened.inbox(DEV), room.inbox(DEV));
}

#[test]
fn until_reads_back_in_the_form_a_park_takes() {
    for text in ["M-0042", PR, "2026-12-17T18:00:00+00:00"] {
        let until: Until = text.parse().expect("an event");
        assert_eq!(until.to_string(), text);
    }
    assert!(matches!("M-0042".parse(), Ok(Until::Answer(_))));
    assert!(matches!(PR.parse(), Ok(Until::Settled(_))));
    assert!(matches!("2026-12-17T18:00:00+00:00".parse(), Ok(Until::Time(_))));
    for text in ["", "M-42", "tomorrow", "https://github.com/o/r/issues/7"] {
        assert!(text.parse::<Until>().is_err(), "{text:?}");
    }
}
