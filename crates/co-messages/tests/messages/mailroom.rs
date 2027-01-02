//! The daemon's log: a start from the store's history writes the genesis line, every later line chains to the one
//! before, and a start over a log another hand changed stops at the line it changed.

use std::{
    collections::{
        HashMap,
        HashSet,
    },
    fs::{
        self,
        OpenOptions,
    },
    io::Write,
    path::PathBuf,
    process::Command,
    sync::{
        Arc,
        Barrier,
        atomic::{
            AtomicBool,
            Ordering,
        },
    },
    thread,
    time::Duration,
};

use co_core::At;
use co_github::{
    Part,
    Work,
};
use co_messages::messages::{
    HELD,
    WATCHER,
    mailroom::{
        History,
        Line,
        Mailroom,
        MailroomError,
        Writer,
        Written,
    },
    record::{
        Genesis,
        MessageId,
        Read,
        Record,
        Sent,
    },
    room::Room,
};
use co_store::action::Action;
use sha2::{
    Digest,
    Sha256,
};
use tempfile::TempDir;

const AT: &str = "2026-12-17T16:00:00+00:00";
const DEV: &str = "local_dev";
const LEAD: &str = "local_lead";

fn at() -> At {
    AT.parse().expect("a moment")
}

/// Ids in the daemon's range, as the mailroom appends them.
pub(crate) fn id(n: u32) -> MessageId {
    format!("M-{}", 200_000 + n).parse().expect("an id")
}

pub(crate) fn sent(n: u32, sender: &str, to: &str) -> Record {
    Record::Sent(Sent {
        id: id(n),
        at: at(),
        sender: sender.into(),
        name: sender.into(),
        to: vec![to.into()],
        address: to.into(),
        text: format!("message {n}, ünïcode"),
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

pub(crate) fn read(n: u32, reader: &str) -> Record {
    Record::Read(Read {
        id: id(n),
        reader: reader.into(),
        at: at(),
    })
}

/// The store's history: two messages from the lead and the developer's read of the first.
fn history() -> History {
    let log: String = [sent(1, LEAD, DEV), sent(2, LEAD, DEV), read(1, DEV)]
        .iter()
        .map(|r| r.line().expect("a line") + "\n")
        .collect();
    History {
        tasks: "9a8b7c".into(),
        log: log.into_bytes(),
    }
}

/// A mailroom's folder.
pub(crate) struct Log {
    _folder: TempDir,
    path: PathBuf,
}

impl Log {
    /// One that no mailroom started yet.
    fn new() -> Log {
        let folder = tempfile::tempdir().expect("a folder");
        Log {
            path: folder.path().join("messages"),
            _folder: folder,
        }
    }

    /// One started from [`history`] with three messages appended after its genesis line.
    pub(crate) fn started() -> Log {
        let log = Log::new();
        let room =
            Room::of(Mailroom::start(&log.path, &history(), at()).expect("a start"));
        room.add(vec![sent(3, DEV, LEAD), read(2, DEV)])
            .expect("an append");
        room.add(vec![sent(4, LEAD, DEV)]).expect("an append");
        log
    }

    /// Its room, opened.
    pub(crate) fn opened(&self) -> Room {
        Room::of(Mailroom::open(&self.path).expect("an open"))
    }

    /// The last message that [`Log::grow`] leaves.
    const LONG: u32 = 64;

    /// Appends to `room`, which is this log's, messages up to [`Log::LONG`] and reads of some: over 10 MB in lines
    /// of up to 450 KB, more than an open holds at once in all its batches.
    fn grow(&self, room: &Room) {
        for n in 5..=Log::LONG {
            let (from, to) = if n % 3 == 0 { (DEV, LEAD) } else { (LEAD, DEV) };
            let Record::Sent(mut long) = sent(n, from, to) else {
                unreachable!("a message")
            };
            long.text = format!("{n} ").repeat((n as usize * 7919) % 150_000 + 1);
            room.add(vec![Record::Sent(long)]).expect("an append");
            if n % 4 == 0 {
                room.add(vec![read(n - 1, to)]).expect("an append");
            }
        }
    }

    /// The file the daemon writes.
    fn current(&self) -> PathBuf {
        self.path.join("events.jsonl")
    }

    /// That file's lines.
    fn lines(&self) -> Vec<String> {
        fs::read_to_string(self.current())
            .expect("the log")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Writes `lines` in their place.
    fn write(&self, lines: &[String]) {
        fs::write(
            self.current(),
            lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
        )
        .expect("a write");
    }
}

/// `body`, a record's line, as the daemon's file holds it after the line whose chain is `before`.
fn chained(body: &str, before: &[u8]) -> String {
    let chain = Sha256::new()
        .chain_update(before)
        .chain_update(body.as_bytes())
        .finalize();
    let open = body.strip_suffix('}').expect("an object");
    format!("{open}, \"chain\": \"{}\"}}", hex::encode(chain))
}

/// What a test reads of a room, each as the daemon's answers read it.
trait Look {
    /// The ids of `member`'s unread messages.
    fn unread(&self, member: &str) -> Vec<MessageId>;
    /// Whether `member` has the same mail there as `other` has here.
    fn alike(&self, other: &Room, member: &str) -> bool;
    /// The log as written so far.
    fn written(&self) -> Written;
    /// Message `id`'s line.
    fn line(&self, id: MessageId) -> Option<Line>;
}

impl Look for Room {
    fn unread(&self, member: &str) -> Vec<MessageId> {
        self.read(|mailroom| mailroom.inbox(member).unread().map(|m| m.id).collect())
    }

    fn alike(&self, other: &Room, member: &str) -> bool {
        self.read(|here| other.read(|there| here.inbox(member) == there.inbox(member)))
    }

    fn written(&self) -> Written {
        self.read(Mailroom::written)
    }

    fn line(&self, id: MessageId) -> Option<Line> {
        self.read(|mailroom| mailroom.line(id))
    }
}

#[test]
fn a_start_writes_the_genesis_line_naming_the_tasks_commit_and_the_historys_hash() {
    let log = Log::started();
    let first = &log.lines()[0];
    let genesis: Record = serde_json::from_str(first).expect("a record");
    let expected = Genesis {
        at: at(),
        tasks: "9a8b7c".into(),
        history: hex::encode(Sha256::digest(&history().log)),
    };
    assert_eq!(genesis, Record::Genesis(expected));
    assert_eq!(
        fs::read(log.path.join("0001.jsonl")).expect("the history"),
        history().log
    );
}

#[test]
fn each_line_of_the_daemons_file_carries_its_chain_as_its_last_key() {
    let log = Log::started();
    let found = log.lines();
    assert_eq!(found.len(), 4, "genesis and three appended lines");
    for line in &found {
        let (body, chain) = line.rsplit_once(r#", "chain": ""#).expect("a chain");
        assert_eq!(chain.len(), 64 + 2, "{line}");
        assert!(body.starts_with(r#"{"v": 1, "kind": "#), "{line}");
    }
    assert!(
        found[1].contains("ünïcode"),
        "a message keeps its characters: {}",
        found[1]
    );
}

#[test]
fn a_reopened_log_answers_as_it_did_before_it_stopped() {
    let log = Log::started();
    let room = log.opened();
    assert_eq!(room.unread(DEV), vec![id(4)]);
    assert_eq!(room.unread(LEAD), vec![id(3)]);
    assert_eq!(room.read(Mailroom::next_id), id(5));
}

#[test]
fn a_line_edited_outside_the_daemon_stops_the_start_at_that_line() {
    let log = Log::started();
    let mut found = log.lines();
    found[2] = found[2].replace(r#""reader": "local_dev""#, r#""reader": "local_lead""#);
    log.write(&found);
    let error = Mailroom::open(&log.path).expect_err("a broken chain");
    assert!(
        matches!(error, MailroomError::Broken { line: 3, .. }),
        "{error}"
    );
}

/// Break: parse on threads that count for no part, and the largest cost of a start stands under `unnamed`.
#[test]
fn what_reads_a_log_beside_its_opener_counts_for_the_opener() {
    let log = Log::started();
    log.grow(&log.opened());
    Work::take();
    Part::route("opens a log").does(|| log.opened());
    let work = Work::take();
    let parts: Vec<String> = work.keys().map(ToString::to_string).collect();
    assert!(parts.iter().any(|part| part == "route opens a log"));
    assert!(!parts.iter().any(|part| part == "unnamed"), "{parts:?}");
}

/// A log of many batches, each line of another length: what the open checks and parses beside each other folds as the
/// appends folded it, one after another. Breaks: fold a batch as it is parsed; lose the last one; number a batch's
/// lines from its own start; take a batch's first line for one that follows nothing.
#[test]
fn a_long_log_reopens_as_its_appends_left_it() {
    let log = Log::started();
    let room = log.opened();
    log.grow(&room);
    let reopened = log.opened();
    for member in [LEAD, DEV] {
        assert!(reopened.alike(&room, member), "{member}");
    }
    assert_eq!(reopened.read(Mailroom::next_id), id(Log::LONG + 1));
    for n in 1..=Log::LONG {
        let text = |room: &Room| {
            let line = room.line(id(n)).expect("its line");
            line.message().expect("a read").text
        };
        assert_eq!(text(&reopened), text(&room), "message {n}");
    }
    let next = Log::LONG + 1;
    reopened
        .add(vec![sent(next, LEAD, DEV)])
        .expect("an append");
    drop(reopened);
    assert!(log.opened().unread(DEV).contains(&id(next)));
}

/// Any line of a long log that is edited stops the start there, also where later ones are broken too. Breaks: name the
/// bad line that a thread finds first; take the chain that a batch's last line carries without checking that line.
#[test]
fn the_first_of_the_edited_lines_of_a_long_log_stops_the_start() {
    let log = Log::started();
    log.grow(&log.opened());
    let whole = log.lines();
    for first in (1..whole.len()).step_by(9) {
        let mut edited = whole.clone();
        for line in edited[first..].iter_mut().step_by(7) {
            *line = line.replacen("local_", "lokal_", 1);
        }
        log.write(&edited);
        let error = Mailroom::open(&log.path).expect_err("a broken chain");
        assert!(
            matches!(error, MailroomError::Broken { line, .. } if line == first + 1),
            "line {}: {error}",
            first + 1
        );
    }
}

#[test]
fn a_line_added_by_another_hand_stops_the_start_at_that_line() {
    for forged in [
        sent(5, LEAD, DEV).line().expect("a line"),
        // A forged line that copies the chain of the line before it.
        {
            let found = Log::started().lines();
            let chain = found[3].rsplit_once(", ").expect("a chain").1.to_owned();
            sent(5, LEAD, DEV)
                .line()
                .expect("a line")
                .trim_end_matches('}')
                .to_owned()
                + ", "
                + &chain
        },
    ] {
        let log = Log::started();
        let mut found = log.lines();
        found.push(forged);
        log.write(&found);
        let error = Mailroom::open(&log.path).expect_err("a broken chain");
        assert!(
            matches!(error, MailroomError::Broken { line: 5, .. }),
            "{error}"
        );
    }
}

#[test]
fn a_line_removed_from_the_daemons_file_stops_the_start_where_it_was() {
    let log = Log::started();
    let mut found = log.lines();
    found.remove(2);
    log.write(&found);
    let error = Mailroom::open(&log.path).expect_err("a broken chain");
    assert!(
        matches!(error, MailroomError::Broken { line: 3, .. }),
        "{error}"
    );
}

#[test]
fn a_history_edited_after_the_start_stops_the_next_start() {
    let log = Log::started();
    let edited = String::from_utf8(history().log)
        .expect("text")
        .replace("message 2", "message two");
    fs::write(log.path.join("0001.jsonl"), edited).expect("a write");
    let error = Mailroom::open(&log.path).expect_err("another history");
    assert!(matches!(error, MailroomError::History { .. }), "{error}");
}

#[test]
fn a_file_that_starts_with_no_genesis_line_is_refused() {
    let log = Log::started();
    let found = log.lines();
    log.write(&found[1..]);
    let error = Mailroom::open(&log.path).expect_err("no genesis");
    assert!(
        matches!(error, MailroomError::Broken { line: 1, .. }),
        "its chain starts nowhere: {error}"
    );
}

#[test]
fn a_torn_last_line_is_moved_aside_and_the_log_goes_on_from_the_line_before() {
    let log = Log::started();
    let whole = fs::read(log.current()).expect("the log");
    let torn = br#"{"v": 1, "kind": "sent", "id": "M-0005", "at": "#;
    OpenOptions::new()
        .append(true)
        .open(log.current())
        .and_then(|mut file| file.write_all(torn))
        .expect("a torn write");
    let room = log.opened();
    assert_eq!(
        fs::read(log.current()).expect("the log"),
        whole,
        "cut back to whole lines"
    );
    let aside = log.path.join(format!("torn-{}.txt", whole.len()));
    assert_eq!(fs::read(&aside).expect("the torn line"), torn);
    room.add(vec![sent(5, LEAD, DEV)]).expect("an append");
    let reopened = log.opened();
    assert_eq!(reopened.unread(DEV), vec![id(4), id(5)]);
}

#[test]
fn an_append_onto_a_tail_this_mailroom_did_not_write_is_refused_and_the_next_start_keeps_every_line_it_wrote()
 {
    let log = Log::started();
    let room = log.opened();
    room.add(vec![sent(5, LEAD, DEV)]).expect("an append");
    let whole = fs::read(log.current()).expect("the log");
    // What a write that failed and could not be cut off leaves.
    let torn = br#"{"v": 1, "kind": "sent", "id": "M-0006", "at": "#;
    OpenOptions::new()
        .append(true)
        .open(log.current())
        .and_then(|mut file| file.write_all(torn))
        .expect("a torn write");
    let error = room
        .add(vec![sent(6, LEAD, DEV)])
        .expect_err("the tail is not its own");
    let size = |n: usize| u64::try_from(n).expect("a size");
    assert!(
        matches!(error, MailroomError::Length { wrote, found, .. }
            if wrote == size(whole.len()) && found == size(whole.len() + torn.len())),
        "{error}"
    );
    assert_eq!(
        fs::read(log.current()).expect("the log").len(),
        whole.len() + torn.len(),
        "nothing joined the tail"
    );
    drop(room);
    let reopened = log.opened();
    assert_eq!(fs::read(log.current()).expect("the log"), whole);
    assert_eq!(reopened.unread(DEV), vec![id(4), id(5)]);
}

#[test]
fn two_starts_at_once_leave_one_log_that_opens_and_refuse_the_other() {
    for round in 0..8 {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("messages");
        let together = Arc::new(Barrier::new(2));
        let starts = [false, true].map(|longer| {
            let (path, together) = (path.clone(), Arc::clone(&together));
            thread::spawn(move || {
                let mut history = history();
                if longer {
                    let line = read(2, DEV).line().expect("a line") + "\n";
                    history.log.extend_from_slice(line.as_bytes());
                }
                together.wait();
                Mailroom::start(&path, &history, at()).map(drop)
            })
        });
        let results = starts.map(|start| start.join().expect("a start"));
        let refused = results
            .iter()
            .filter(|result| matches!(result, Err(MailroomError::Started { .. })))
            .count();
        assert_eq!(
            (
                results.iter().filter(|result| result.is_ok()).count(),
                refused
            ),
            (1, 1),
            "round {round}: {results:?}"
        );
        Mailroom::open(&path).unwrap_or_else(|e| panic!("round {round}: {e}"));
    }
}

#[test]
fn a_start_cut_before_its_log_appeared_is_not_started_and_the_next_start_finishes_it() {
    let log = Log::new();
    assert!(!Mailroom::started(&log.path));
    Mailroom::start(&log.path, &history(), at()).expect("a start");
    assert!(Mailroom::started(&log.path));
    // What a start cut after it wrote the history leaves: the history and the lock, and no log.
    fs::remove_file(log.current()).expect("the log taken away");
    assert!(!Mailroom::started(&log.path));
    Mailroom::open(&log.path).expect_err("no log to open");
    let room =
        Room::of(Mailroom::start(&log.path, &history(), at()).expect("the next start"));
    assert_eq!(room.unread(DEV), [id(2)]);
}

#[test]
fn a_start_where_a_log_is_already_is_refused_and_leaves_it() {
    let log = Log::started();
    let before = fs::read(log.current()).expect("the log");
    let again = History {
        tasks: "other".into(),
        log: Vec::new(),
    };
    let error = Mailroom::start(&log.path, &again, at()).expect_err("a log is there");
    assert!(matches!(error, MailroomError::Started { .. }), "{error}");
    assert_eq!(fs::read(log.current()).expect("the log"), before);
    assert_eq!(
        fs::read(log.path.join("0001.jsonl")).expect("the history"),
        history().log
    );
}

#[test]
fn a_message_that_names_a_member_twice_reaches_its_inbox_once() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("messages");
    let room = Room::of(Mailroom::start(&path, &history(), at()).expect("a start"));
    let Record::Sent(mut twice) = sent(3, LEAD, DEV) else {
        unreachable!("a message")
    };
    twice.to = vec![DEV.into(), DEV.into(), LEAD.into()];
    room.add(vec![Record::Sent(twice)]).expect("an append");
    assert_eq!(room.unread(DEV), vec![id(2), id(3)]);
    assert_eq!(room.unread(LEAD), vec![id(3)]);
}

#[test]
fn a_file_whose_first_line_chains_from_the_start_but_is_no_genesis_line_or_that_is_empty_is_refused()
 {
    let body = sent(1, LEAD, DEV).line().expect("a line");
    let forged = chained(&body, &[0; 32]);
    for lines in [vec![forged], Vec::new()] {
        let log = Log::started();
        log.write(&lines);
        let error = Mailroom::open(&log.path).expect_err("no genesis");
        assert!(matches!(error, MailroomError::NoGenesis { .. }), "{error}");
    }
}

#[test]
fn a_start_that_stopped_before_its_log_appeared_starts_again_from_the_history_it_is_given()
 {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("messages");
    fs::create_dir(&path).expect("a folder");
    fs::write(path.join("0001.jsonl"), b"{\"v\": 1, \"kind\": \"se")
        .expect("a cut history");
    fs::write(path.join("genesis.jsonl"), b"{\"v\": 1, \"kind\": \"gen")
        .expect("a cut genesis line");
    let room = Room::of(Mailroom::start(&path, &history(), at()).expect("a start"));
    assert_eq!(room.unread(DEV), vec![id(2)]);
    assert_eq!(
        fs::read(path.join("0001.jsonl")).expect("the history"),
        history().log
    );
    assert!(
        !path.join("genesis.jsonl").exists(),
        "the genesis line is in the log alone"
    );
    Mailroom::open(&path).expect("a reopen");
}

#[test]
fn a_read_marks_only_the_readers_unread_messages_it_names_and_answers_them_in_log_order()
{
    let log = Log::started();
    let room = log.opened();
    room.add(vec![sent(5, LEAD, DEV), sent(6, LEAD, DEV)])
        .expect("an append");
    let before = log.lines().len();
    let asked = [id(6), id(4), id(4), id(3), id(1), id(9)];
    let marked = room.mark_read(DEV, &asked, at()).expect("a read");
    assert_eq!(marked, vec![id(4), id(6)]);
    assert_eq!(room.unread(DEV), vec![id(5)]);
    assert_eq!(room.unread(LEAD), vec![id(3)]);
    assert_eq!(log.lines().len(), before + 2);
    let reopened = log.opened();
    assert_eq!(reopened.unread(DEV), vec![id(5)]);
}

#[test]
fn a_read_that_names_nothing_unread_of_the_readers_appends_nothing() {
    let log = Log::started();
    let room = log.opened();
    let before = log.lines();
    let marked = room
        .mark_read(DEV, &[id(1), id(2), id(3), id(9)], at())
        .expect("a read");
    assert_eq!(marked, Vec::<MessageId>::new());
    assert_eq!(log.lines(), before);
    assert_eq!(
        room.mark_read(DEV, &[], at()).expect("a read"),
        Vec::<MessageId>::new()
    );
    assert_eq!(room.unread(DEV), vec![id(4)]);
}

/// Break: leave a read message's entry in the inbox's id index; its read asks then stop counting toward `load`.
#[test]
fn a_backlog_read_in_one_call_marks_every_message_read_in_log_order_and_reopens_the_same()
{
    let log = Log::started();
    let room = log.opened();
    let backlog: Vec<Record> = (5..=404).map(|n| sent(n, LEAD, DEV)).collect();
    room.add(backlog).expect("an append");
    room.add(vec![sent(405, DEV, LEAD)]).expect("an append");
    let before = log.lines().len();
    let mut asked: Vec<MessageId> = (4..=404).rev().map(id).collect();
    asked.extend([id(200), id(3), id(405), id(999)]);
    let marked = room.mark_read(DEV, &asked, at()).expect("a read");
    assert_eq!(marked, (4..=404).map(id).collect::<Vec<_>>());
    assert_eq!(room.unread(DEV), Vec::<MessageId>::new());
    assert_eq!(room.unread(LEAD), vec![id(3), id(405)]);
    room.read(|mailroom| {
        let read = mailroom.inbox(DEV);
        assert_eq!(read.load(), read.queue().count());
    });
    assert_eq!(log.lines().len(), before + 401);
    room.add(vec![sent(406, LEAD, DEV)]).expect("an append");
    assert_eq!(room.unread(DEV), vec![id(406)]);
    let reopened = log.opened();
    assert!(reopened.alike(&room, DEV));
    assert!(reopened.alike(&room, LEAD));
}

fn ids(messages: &[Sent]) -> Vec<MessageId> {
    messages.iter().map(|m| m.id).collect()
}

#[test]
fn a_members_messages_are_every_one_to_or_from_it_read_or_not_from_the_history_on() {
    let log = Log::started();
    let room = log.opened();
    room.add(vec![sent(5, LEAD, "local_other")])
        .expect("an append");
    let mine = room.written().messages(DEV).expect("a read");
    assert_eq!(ids(&mine), [id(1), id(2), id(3), id(4)]);
    assert_eq!(
        ids(&room.written().messages("local_other").expect("a read")),
        [id(5)]
    );
}

/// Whether the owner's hold was told, and to whom, is read from the watcher's lines alone. Breaks: count another
/// sender's line, or one from before the moment; or read the whole log, which takes longer with each message.
#[test]
fn the_watcher_s_texts_since_a_moment_name_who_heard_each() {
    let log = Log::started();
    let room = log.opened();
    let word = |n: u32, seconds: u64, sender: &str, to: &[&str], text: &str| {
        let Record::Sent(line) = sent(n, sender, to[0]) else {
            unreachable!("a message")
        };
        Record::Sent(Sent {
            at: at() + Duration::from_secs(seconds),
            to: to.iter().map(|to| (*to).to_owned()).collect(),
            text: text.to_owned(),
            ..line
        })
    };
    room.add(vec![
        word(5, 0, WATCHER, &["local_a"], &HELD),
        word(6, 60, WATCHER, &["local_b", "local_c"], &HELD),
        word(7, 61, WATCHER, &["local_d"], &HELD),
        word(8, 62, WATCHER, &["local_d"], "T-0001: merged."),
        word(9, 63, LEAD, &["local_e"], &HELD),
    ])
    .expect("an append");
    let mut kept = log.lines();
    let other = kept
        .iter_mut()
        .find(|line| line.contains("local_e"))
        .expect("another sender's line");
    *other = other.replacen("local_e", "local_f", 1);
    log.write(&kept);
    let told = room
        .read(|mailroom| mailroom.watcher_lines(at() + Duration::from_secs(60)))
        .heard()
        .expect("a read of the watcher's lines alone");
    let heard = |to: &[&str]| {
        to.iter()
            .map(|to| (*to).to_owned())
            .collect::<HashSet<String>>()
    };
    assert_eq!(
        told,
        HashMap::from([
            (HELD.to_owned(), heard(&["local_b", "local_c", "local_d"])),
            ("T-0001: merged.".to_owned(), heard(&["local_d"])),
        ])
    );
}

/// A message's line is found by its id in the history or the daemon's file, the open's or an append's. Break: an
/// append's lines placed from the file's start; in `ById::put`, each new id put at the end.
#[test]
fn a_message_is_found_by_its_id_in_the_history_or_the_daemons_file() {
    let log = Log::started();
    let room = log.opened();
    // The eighth is logged before the seventh.
    room.add(vec![
        sent(5, LEAD, DEV),
        sent(6, DEV, LEAD),
        sent(8, LEAD, DEV),
        sent(7, DEV, LEAD),
    ])
    .expect("an append");
    let reopened = log.opened();
    for room in [&room, &reopened] {
        let found = |n| {
            room.line(id(n))
                .map(|line| line.message().map(|m| (m.id, m.sender)).expect("a read"))
        };
        assert_eq!(found(1), Some((id(1), LEAD.to_owned())));
        assert_eq!(found(2), Some((id(2), LEAD.to_owned())));
        assert_eq!(found(3), Some((id(3), DEV.to_owned())));
        assert_eq!(found(5), Some((id(5), LEAD.to_owned())));
        assert_eq!(found(6), Some((id(6), DEV.to_owned())));
        assert_eq!(found(7), Some((id(7), DEV.to_owned())));
        assert_eq!(found(8), Some((id(8), LEAD.to_owned())));
        assert_eq!(found(9), None);
    }
}

/// What lies at a place is read by that place, in the order it was sent, also once the log is opened again. Breaks: answer what
/// lies at another piece, or what went to a member by name.
#[test]
fn what_lies_at_a_piece_is_found_by_its_place() {
    let key = |row: &str| format!("developer/work/T-0001/{row}");
    let log = Log::started();
    let room = log.opened();
    room.add(vec![
        sent(5, LEAD, &key("Menu")),
        sent(6, LEAD, &key("Door")),
        sent(7, LEAD, DEV),
        sent(8, DEV, &key("Menu")),
    ])
    .expect("an append");
    let at = |room: &Room, rows: &[&str]| {
        let keys = rows.iter().map(|row| key(row).parse::<Action>());
        let places: Vec<String> =
            keys.map(|key| key.expect("an action").place()).collect();
        let lines = room.read(|mailroom| mailroom.lines_at(&places));
        let read: Result<Vec<Sent>, _> =
            lines.iter().map(|(line, _)| line.message()).collect();
        ids(&read.expect("a read"))
    };
    for room in [&room, &log.opened()] {
        assert_eq!(at(room, &["Menu"]), [id(5), id(8)]);
        assert_eq!(at(room, &["Menu", "Door"]), [id(5), id(6), id(8)]);
        assert_eq!(at(room, &["Till"]), []);
    }
}

/// A message's line edited after the fold read it refuses its show, in the history or the daemon's file, at the same
/// length or cut short, while an untouched line still reads. Breaks: `Line::message` skipping the digest check; an
/// append counting no lines.
#[test]
fn a_message_line_edited_or_cut_since_it_was_read_refuses_its_show() {
    let log = Log::started();
    let room = log.opened();
    room.add(vec![sent(5, LEAD, DEV)]).expect("an append");
    room.add(vec![sent(6, DEV, LEAD)]).expect("an append");
    let shown = |n| room.line(id(n)).expect("its line").message();
    let history = log.path.join("0001.jsonl");
    let text = fs::read_to_string(&history).expect("the history");
    fs::write(&history, text.replacen("message 1", "massage 1", 1)).expect("a write");
    assert!(matches!(shown(1), Err(MailroomError::Rewritten { .. })));
    assert_eq!(shown(2).map(|m| m.id).expect("an untouched line"), id(2));
    let mut kept = log.lines();
    let last = kept.len() - 1;
    kept[last] = kept[last].replacen("message 6", "massage 6", 1);
    log.write(&kept);
    assert!(matches!(
        shown(6),
        Err(MailroomError::Rewritten { line: 6, .. })
    ));
    assert_eq!(shown(5).map(|m| m.id).expect("an untouched line"), id(5));
    log.write(&kept[..last - 1]);
    assert!(matches!(
        shown(5),
        Err(MailroomError::Rewritten { line: 5, .. })
    ));
}

#[test]
fn a_line_another_hand_appended_past_the_mailrooms_end_is_never_read() {
    let log = Log::started();
    let room = log.opened();
    let line = sent(6, LEAD, DEV).line().expect("a line");
    OpenOptions::new()
        .append(true)
        .open(log.current())
        .and_then(|mut file| writeln!(file, "{line}"))
        .expect("an append by another hand");
    assert!(room.line(id(6)).is_none());
    assert_eq!(
        ids(&room.written().messages(DEV).expect("a read")),
        [id(1), id(2), id(3), id(4)]
    );
}

#[test]
fn what_was_written_reads_as_it_was_when_taken_while_the_mailroom_appends_on() {
    let log = Log::started();
    let room = log.opened();
    let before = room.written();
    room.add(vec![sent(7, LEAD, DEV)]).expect("an append");
    assert_eq!(
        ids(&before.messages(DEV).expect("a read")),
        [id(1), id(2), id(3), id(4)]
    );
    let after = room.written().messages(DEV).expect("a read");
    assert_eq!(ids(&after), [id(1), id(2), id(3), id(4), id(7)]);
}

#[test]
fn a_daemons_file_cut_below_what_was_written_is_refused_not_read_short() {
    let log = Log::started();
    let room = log.opened();
    let written = room.written();
    let kept = log.lines();
    log.write(&kept[..kept.len() - 1]);
    assert!(matches!(
        written.messages(DEV),
        Err(MailroomError::Length { .. })
    ));
}

#[test]
fn a_line_rewritten_in_place_at_the_same_length_refuses_the_read() {
    let log = Log::started();
    let room = log.opened();
    let written = room.written();
    let mut kept = log.lines();
    let last = kept.len() - 1;
    kept[last] = kept[last].replacen("message 4", "massage 4", 1);
    log.write(&kept);
    assert!(matches!(
        written.messages(DEV),
        Err(MailroomError::Broken { .. })
    ));
}

/// Breaks: read the lines a block cuts in two as two; read on once enough is found; read what another hand appended.
#[test]
fn the_newest_messages_are_read_from_the_end_and_no_further_than_asked() {
    let log = Log::started();
    let room = log.opened();
    let text = "é".repeat(400_000);
    let long = |n| match sent(n, LEAD, DEV) {
        Record::Sent(sent) => Record::Sent(Sent {
            text: text.clone(),
            ..sent
        }),
        other => other,
    };
    room.add(vec![long(7), sent(8, LEAD, "local_other"), long(9)])
        .expect("an append");
    let line = sent(10, LEAD, DEV).line().expect("a line");
    OpenOptions::new()
        .append(true)
        .open(log.current())
        .and_then(|mut file| writeln!(file, "{line}"))
        .expect("an append by another hand");
    let newest = |most: usize| {
        let mut found = Vec::new();
        let read = room.written().newest_of(&[DEV], |sent| {
            found.push(sent);
            found.len() < most
        });
        read.map(|()| found)
    };
    let all = newest(9).expect("a read");
    assert_eq!(ids(&all), [id(9), id(7), id(4), id(3), id(2), id(1)]);
    assert!(
        all[..2].iter().all(|sent| sent.text == text),
        "a text cut short"
    );
    let history = log.path.join("0001.jsonl");
    fs::write(&history, format!("no record of {DEV}\n")).expect("a write");
    assert_eq!(ids(&newest(1).expect("a read")), [id(9)]);
    assert!(newest(9).is_err());
}

#[test]
fn a_history_rewritten_after_the_start_refuses_the_read() {
    let log = Log::started();
    let room = log.opened();
    let written = room.written();
    let history = log.path.join("0001.jsonl");
    let text = fs::read_to_string(&history).expect("the history");
    fs::write(&history, text.replacen("message 1", "massage 1", 1)).expect("a write");
    assert!(matches!(
        written.messages(DEV),
        Err(MailroomError::History { .. })
    ));
}

/// Break: let the lock go by closing its file, and a child that starts at that moment keeps it.
#[test]
fn one_writer_holds_a_mailroom_until_it_lets_go() {
    let folder = tempfile::tempdir().expect("a folder");
    let messages = folder.path().join("messages");
    let first = Writer::hold(&messages).expect("the first writer");
    assert!(matches!(
        Writer::hold(&messages),
        Err(MailroomError::Held { .. })
    ));
    drop(first);
    let going = AtomicBool::new(true);
    thread::scope(|scope| {
        scope.spawn(|| {
            while going.load(Ordering::Relaxed) {
                Command::new("true").status().expect("a child");
            }
        });
        let next = (0..1000).find_map(|_| Writer::hold(&messages).err());
        going.store(false, Ordering::Relaxed);
        assert!(next.is_none(), "{next:?}");
    });
}

/// A history as a tasks branch may hold it: blank lines between its records, and no end after the last.
fn ragged(last: &str) -> History {
    let line = |record: Record| record.line().expect("a line");
    let log = format!(
        "{}\n\n{}\n  \n{last}",
        line(sent(1, LEAD, DEV)),
        line(sent(2, LEAD, DEV))
    );
    History {
        tasks: "9a8b7c".into(),
        log: log.into_bytes(),
    }
}

#[test]
fn a_history_with_blank_lines_and_no_last_end_starts_opens_and_reads() {
    let log = Log::new();
    let last = read(1, DEV).line().expect("a line");
    Mailroom::start(&log.path, &ragged(&last), at()).expect("a start");

    let room = log.opened();
    assert_eq!(room.unread(DEV), vec![id(2)]);
    assert_eq!(
        ids(&room.written().messages(DEV).expect("a read")),
        [id(1), id(2)]
    );
}

#[test]
fn a_history_line_that_is_no_record_refuses_the_start_at_its_number_counting_blank_lines()
{
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("messages");
    let error = Mailroom::start(&path, &ragged("{\"v\": 1, \"kind\": \"se"), at())
        .expect_err("no record");
    assert!(
        matches!(error, MailroomError::Line { line: 5, .. }),
        "{error}"
    );
}

/// A line of a kind that only a later co writes, such as a new stop. Break: refuse a kind this co does not know, and no
/// daemon starts once the company goes back to the co before.
#[test]
fn a_line_of_a_later_cos_kind_is_read_past_and_the_log_goes_on() {
    let log = Log::started();
    let mut found = log.lines();
    let (_, last) = found[found.len() - 1]
        .rsplit_once(r#", "chain": ""#)
        .expect("a chain");
    let before = hex::decode(last.trim_end_matches(r#""}"#)).expect("a hash");
    let later =
        format!(r#"{{"v": 1, "kind": "of_a_later_co", "by": "{DEV}", "at": "{AT}"}}"#);
    found.push(chained(&later, &before));
    log.write(&found);

    let room = log.opened();
    assert_eq!(room.unread(DEV), [id(4)]);
    room.add(vec![sent(5, LEAD, DEV)]).expect("an append");
    drop(room);
    assert_eq!(log.opened().unread(DEV), [id(4), id(5)]);
}

/// The second member's answer goes to who asked, and closes the ask in both queues, from the log alone too.
/// Break: read the sender as the member it left, and the first ask stays open.
#[test]
fn a_moved_ask_leaves_the_first_queue_and_its_answer_reaches_who_asked() {
    const NEXT: &str = "local_next";
    let queues = |room: &Room| {
        room.read(|mailroom| {
            [DEV, NEXT, LEAD].map(|member| {
                mailroom
                    .inbox(member)
                    .queue()
                    .map(|ask| ask.id)
                    .collect::<Vec<_>>()
            })
        })
    };
    let log = Log::started();
    let room = log.opened();
    room.add(vec![sent(5, LEAD, DEV)]).expect("an append");
    assert!(queues(&room)[0].contains(&id(5)));
    let Record::Sent(mut moved) = sent(6, LEAD, NEXT) else {
        unreachable!("a message")
    };
    moved.reply = Some(id(5));
    moved.moved_from = Some(DEV.into());
    room.add(vec![Record::Sent(moved)]).expect("an append");
    let Record::Sent(mut answer) = sent(7, NEXT, LEAD) else {
        unreachable!("a message")
    };
    let after = |room: &Room| {
        let [first, second, _] = queues(room);
        (first.contains(&id(5)), second)
    };
    assert_eq!(after(&room), (false, vec![id(6)]));
    drop(room);
    let room = log.opened();
    assert_eq!(after(&room), (false, vec![id(6)]));
    answer.answer = true;
    answer.reply = Some(id(6));
    room.add(vec![Record::Sent(answer)]).expect("an append");
    assert_eq!(after(&room), (false, vec![]));
    assert!(room.unread(LEAD).contains(&id(7)));
}
