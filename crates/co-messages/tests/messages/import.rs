//! The daemon's file beside Python's: each line Python's co logged, kept there as an imported record, folds in as
//! Python's at every start, and the daemon's own ids start at its floor, each taken once.

use std::{
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::At;
use co_fixtures::logs::Warnings;
use co_messages::messages::{
    mailroom::{
        History,
        Mailroom,
        MailroomError,
    },
    record::{
        Called,
        Decided,
        Genesis,
        Imported,
        MessageId,
        Read,
        Record,
        Sent,
    },
    room::Room,
};
use sha2::{
    Digest,
    Sha256,
};
use tempfile::TempDir;

use crate::messages::numbered as id;

const AT: &str = "2026-12-17T16:00:00+00:00";
const DEV: &str = "local_dev";
const LEAD: &str = "local_lead";
/// What Python's co writes: `messages._line("sent", …)` of M-0004 from the lead to the developer, then a read mark of
/// the lead's as `messages._read` writes it, at a fixed time.
const PYTHON: &str = include_str!("../data/python-lines.jsonl");

fn at() -> At {
    AT.parse().expect("a moment")
}

fn sent(n: u32, sender: &str, to: &str, text: &str) -> Record {
    Record::Sent(Sent {
        id: id(n),
        at: at(),
        sender: sender.into(),
        name: sender.into(),
        to: vec![to.into()],
        address: to.into(),
        text: text.into(),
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

/// A record as a file holds it.
trait InFile {
    /// Its line with the end of it.
    fn file_line(&self) -> String;
}

impl InFile for Record {
    fn file_line(&self) -> String {
        self.line().expect("a line") + "\n"
    }
}

/// A daemon folder whose mailroom started from a history of two messages from the lead and the developer's read of
/// the first.
struct Daemon {
    _home: TempDir,
    folder: PathBuf,
}

impl Daemon {
    fn started() -> Daemon {
        let home = tempfile::tempdir().expect("a home");
        let read = Record::Read(Read {
            id: id(1),
            reader: DEV.into(),
            at: at(),
        });
        let log = [sent(1, LEAD, DEV, "one"), sent(2, LEAD, DEV, "two"), read]
            .iter()
            .map(InFile::file_line)
            .collect::<String>();
        let folder = home.path().join("daemon");
        let history = History {
            tasks: "9a8b7c".into(),
            log: log.into_bytes(),
        };
        Mailroom::start(&folder, &history, at()).expect("a start");
        Daemon {
            _home: home,
            folder,
        }
    }

    /// The room over its mailroom, opened.
    fn room(&self) -> Room {
        Room::of(Mailroom::open(&self.folder).expect("the mailroom"))
    }

    fn own(&self) -> PathBuf {
        self.folder.join("events.jsonl")
    }

    /// `text` appended to the file at `path`.
    fn append(path: &Path, text: &str) {
        let mut file = OpenOptions::new()
            .append(true)
            .open(path)
            .expect("the file");
        file.write_all(text.as_bytes()).expect("an append");
    }

    /// `record` appended to the mailroom's file with its chain, as a writer other than `append` would.
    fn chain(&self, record: &Record) {
        self.chain_line(&record.line().expect("a line"));
    }

    /// `body`, a line without its end, appended to the mailroom's file with its chain.
    fn chain_line(&self, body: &str) {
        let own = self.own();
        let text = fs::read_to_string(&own).expect("the mailroom's file");
        let last = text.lines().last().expect("a line");
        let previous = &last[last.len() - 66..last.len() - 2];
        let open = body.strip_suffix('}').expect("an object");
        let mut chain = Sha256::new();
        chain.update(hex::decode(previous).expect("a chain"));
        chain.update(open.as_bytes());
        chain.update(b"}");
        let line = format!(
            "{open}, \"chain\": \"{}\"}}\n",
            hex::encode(chain.finalize())
        );
        Daemon::append(&own, &line);
    }

    /// Each line of `text`, which Python's co wrote to the store's current file, kept in the mailroom's file as an
    /// imported record.
    fn import(&self, text: &str) {
        let mut offset = 0;
        for line in text.lines() {
            self.chain(&Record::Imported(Imported {
                line: line.to_owned(),
                file: "events.jsonl".into(),
                offset,
            }));
            offset += line.len() as u64 + 1;
        }
    }
}

/// Each line Python's co logged, kept in the daemon's file, folds in at a start: its message is unread. Break: `open`
/// folding no imported record.
#[test]
fn a_start_folds_each_imported_line() {
    let daemon = Daemon::started();
    daemon.import(PYTHON);
    let unread: Vec<MessageId> = daemon
        .room()
        .read(|mailroom| mailroom.inbox(DEV).unread().map(|m| m.id).collect());
    assert_eq!(unread, [id(2), id(4)]);
}

/// A message Python's co logged, imported after the genesis, reads as any other: `co msg show` finds it by its id and
/// `co msg inbox --all` lists it among the member's. Break: `Written` reading only the file's own sent lines.
#[test]
fn an_imported_message_shows_and_lists_as_a_sent_one() {
    let daemon = Daemon::started();
    daemon.import(PYTHON);
    let room = daemon.room();
    let (line, written) =
        room.read(|mailroom| (mailroom.line(id(4)), mailroom.written()));
    let shown = line.expect("its line").message().expect("a read");
    assert_eq!(
        (shown.sender, shown.text),
        (LEAD.to_owned(), "from python, ünïcode".to_owned())
    );
    let listed: Vec<MessageId> = written
        .messages(DEV)
        .expect("a read")
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(listed, [id(1), id(2), id(4)]);
}

/// A daemon file whose imported line holds a kind only the daemon writes, chained there by another hand, does not open.
/// Break: `open` folding the inner line unchecked.
#[test]
fn a_mailroom_whose_imported_line_holds_a_genesis_does_not_open() {
    let daemon = Daemon::started();
    let text = fs::read_to_string(daemon.own()).expect("the mailroom's file");
    let genesis = text.lines().next().expect("its genesis line");
    let nested = Record::Imported(Imported {
        line: genesis.to_owned(),
        file: "events.jsonl".into(),
        offset: 0,
    });
    daemon.chain(&nested);
    assert!(matches!(
        Mailroom::open(&daemon.folder),
        Err(MailroomError::ImportKind { kind: "genesis" })
    ));
}

/// A later co wrote kinds this one does not know. Break: refuse such a line, and one of them keeps every earlier co from
/// the log; or leave it out of the chain, and the next append breaks it.
#[test]
fn a_line_of_a_kind_nobody_knows_is_skipped_named_once_and_keeps_its_place_in_the_chain()
{
    let daemon = Daemon::started();
    let postcard = r#"{"v": 1, "kind": "postcard", "to": ["local_dev"], "at": 3}"#;
    daemon.chain_line(postcard);
    daemon.chain_line(postcard);
    daemon.import(r#"{"v": 1, "kind": "stamp"}"#);

    let (room, logged) = Warnings::during(|| daemon.room());
    assert_eq!(logged.lines().count(), 1, "{logged}");
    assert!(logged.contains("kinds=postcard 2, stamp 1"), "{logged}");
    room.add(vec![sent(200_003, LEAD, DEV, "three")])
        .expect("an append");
    drop(room);

    let unread = daemon
        .room()
        .read(|mailroom| mailroom.inbox(DEV).unread().count());
    assert_eq!(unread, 2, "two and three; one was read");
}

/// A later co may have written the stop. Break: read past such a line, and merges go on after a stop this one can't read.
#[test]
fn a_line_of_a_kind_nobody_knows_ends_merging_by_itself() {
    let daemon = Daemon::started();
    daemon.chain_line(r#"{"v": 1, "kind": "self_merge_on", "by": "local_lead", "at": "2026-12-17T16:00:00+00:00"}"#);
    let stands = |daemon: &Daemon| {
        daemon
            .room()
            .read(|mailroom| mailroom.self_merge().is_some())
    };
    assert!(stands(&daemon));
    daemon.chain_line(r#"{"v": 1, "kind": "postcard"}"#);
    assert!(!stands(&daemon));
}

/// Break: take every line that does not read for one of an unknown kind, and a damaged message is lost unsaid.
#[test]
fn a_line_of_a_known_kind_that_does_not_read_still_stops_the_start() {
    let daemon = Daemon::started();
    daemon.chain_line(r#"{"v": 1, "kind": "read", "id": 7}"#);
    assert!(matches!(
        Mailroom::open(&daemon.folder),
        Err(MailroomError::Line { line: 2, .. })
    ));
}

/// The kinds only a start or an earlier co wrote are never appended. Break: `allows` letting one of them through.
#[test]
fn a_kind_only_a_start_or_an_earlier_co_wrote_is_not_appended() {
    let daemon = Daemon::started();
    let room = daemon.room();
    let before = fs::read(daemon.own()).expect("the mailroom's file");
    let meeting = "G-0001".parse().expect("a meeting id");
    let records = [
        Record::Genesis(Genesis {
            at: at(),
            tasks: "9a8b7c".into(),
            history: String::new(),
        }),
        Record::Imported(Imported {
            line: sent(4, LEAD, DEV, "Python's").file_line(),
            file: "events.jsonl".into(),
            offset: 0,
        }),
        Record::Meeting(Called {
            id: meeting,
            at: at(),
            topic: "Which base?".into(),
            caller: LEAD.into(),
            attendees: vec![LEAD.into(), DEV.into()],
            task: None,
        }),
        Record::Decided(Decided {
            id: meeting,
            at: at(),
            by: LEAD.into(),
            decision: "main".into(),
            owner: DEV.into(),
        }),
    ];
    for (record, refused) in records
        .into_iter()
        .zip(["genesis", "imported", "meeting", "decided"])
    {
        let error = room.add(vec![record]).expect_err("a kind no append adds");
        assert!(
            matches!(error, MailroomError::NoAppend { kind } if kind == refused),
            "{refused}: {error}"
        );
    }
    assert_eq!(fs::read(daemon.own()).expect("the mailroom's file"), before);
}

/// The daemon numbers from its floor, whatever Python's history and imports hold, and on from the highest it logged; it
/// appends nothing below the floor. Break: `next_id` without its floor, or `allows` taking a Python-range id.
#[test]
fn the_daemon_numbers_from_its_floor_and_refuses_an_id_below_it() {
    let daemon = Daemon::started();
    daemon.import(PYTHON);
    let room = daemon.room();
    assert_eq!(room.read(Mailroom::next_id), MessageId::DAEMON);
    assert!(matches!(
        room.add(vec![sent(5, LEAD, DEV, "under the floor")]),
        Err(MailroomError::BelowFloor { .. })
    ));
    let own = |id: MessageId| {
        Record::Sent(Sent {
            id,
            ..match sent(1, LEAD, DEV, "the daemon's") {
                Record::Sent(sent) => sent,
                _ => unreachable!("a sent record"),
            }
        })
    };
    let next = MessageId::DAEMON.next();
    assert!(
        matches!(
            room.add(vec![own(next), own(next)]),
            Err(MailroomError::Taken { .. })
        ),
        "twice in one append"
    );
    room.add(vec![own(MessageId::DAEMON)]).expect("an append");
    assert!(matches!(
        room.add(vec![own(MessageId::DAEMON)]),
        Err(MailroomError::Taken { .. })
    ));
    assert_eq!(room.read(Mailroom::next_id), next);
    drop(room);
    daemon.import(&sent(9, LEAD, DEV, "Python's").file_line());
    assert_eq!(daemon.room().read(Mailroom::next_id), next);
}

/// A daemon file written before the floor, holding a message below it, still numbers from the floor. Break:
/// `next_id` without its floor.
#[test]
fn a_file_from_before_the_floor_numbers_from_the_floor() {
    let daemon = Daemon::started();
    daemon.chain(&sent(150, LEAD, DEV, "before the floor"));
    assert_eq!(daemon.room().read(Mailroom::next_id), MessageId::DAEMON);
}

/// A history holding an id from the daemon's range: the daemon numbers past it, and past the last id there is it
/// numbers no further, so its next append is refused, never logged under an id from the start of the range. Breaks:
/// `next_id` counting the daemon's own lines alone; an id after the last that starts over.
#[test]
fn the_daemon_numbers_past_a_history_id_in_its_range() {
    for (held, next) in [(200_001, 200_002), (u32::MAX, u32::MAX)] {
        let home = tempfile::tempdir().expect("a home");
        let history = History {
            tasks: "9a8b7c".into(),
            log: sent(held, LEAD, DEV, "past the floor")
                .file_line()
                .into_bytes(),
        };
        let room = Room::of(
            Mailroom::start(&home.path().join("daemon"), &history, at())
                .expect("a start"),
        );
        assert_eq!(room.read(Mailroom::next_id), id(next));
        let added = room.add(vec![sent(next, LEAD, DEV, "the daemon's")]);
        assert_eq!(added.is_ok(), next != held, "{added:?}");
    }
}
