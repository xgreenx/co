//! Which changes on disk and of processes count as a move of which part.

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
    process::{
        Child,
        Command,
    },
    sync::{
        Arc,
        mpsc,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Pid,
    SessionRecord,
    SessionRecords,
};
use co_messages::messages::{
    mailroom::{
        History,
        Mailroom,
    },
    room::{
        Part,
        Room,
    },
};
use co_watch::moves::{
    Moves,
    Sources,
};
use tempfile::TempDir;

/// How long a change may take to be counted.
const COUNTED_WITHIN: Duration = Duration::from_secs(10);

/// A room without a message, whose log lies in `folder`.
pub(crate) fn room(folder: &Path) -> Arc<Room> {
    Arc::new(Room::of(mailroom(folder)))
}

/// A mailroom without a message, whose log lies in `folder`.
pub(crate) fn mailroom(folder: &Path) -> Mailroom {
    let history = History {
        tasks: "9a8b7c".into(),
        log: Vec::new(),
    };
    let at = "2026-12-18T09:00:00+00:00".parse().expect("a moment");
    Mailroom::start(folder, &history, at).expect("a start")
}

/// A company's folders and the room its changes count in.
struct Company {
    home: TempDir,
    room: Arc<Room>,
}

impl Company {
    /// Folders with a journal and an empty list.
    fn open() -> Company {
        let home = tempfile::tempdir().expect("a folder");
        for folder in ["store", "build", "sessions"] {
            fs::create_dir(home.path().join(folder)).expect("a folder");
        }
        let company = Company {
            room: room(&home.path().join("messages")),
            home,
        };
        company.write("T-0001");
        fs::write(company.list(), "unnamed = []").expect("a list");
        company
    }

    fn follow(&self) -> Moves {
        let sources = Sources {
            journal: Some(self.journal()),
            list: self.list(),
            quiet: Some(self.quiet()),
            sessions: SessionRecords(self.home.path().join("sessions")),
        };
        Moves::start(Arc::clone(&self.room), sources).expect("a follower")
    }

    fn journal(&self) -> PathBuf {
        self.home.path().join("store/co-written")
    }

    fn list(&self) -> PathBuf {
        self.home.path().join("build/page.toml")
    }

    fn quiet(&self) -> PathBuf {
        self.home.path().join("quiet")
    }

    /// A write of `task` lands in the store.
    fn write(&self, task: &str) {
        let journal = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.journal());
        writeln!(journal.expect("the journal"), "{task}").expect("a line");
    }

    /// Claude Code writes the record of `session`, as `status`, `updated` milliseconds since 1970.
    fn record(&self, session: &Child, status: &str, updated: i64) {
        let pid = i32::try_from(session.id()).expect("a pid");
        let record = SessionRecord {
            pid: Some(pid),
            proc_start: Some(Pid(pid).read().expect("a process").start().started),
            host_session_id: Some("local_dev".into()),
            status: Some(status.into()),
            updated_at: Some(updated),
            ..SessionRecord::default()
        };
        let text = serde_json::to_vec(&record).expect("a record");
        fs::write(self.home.path().join(format!("sessions/{pid}.json")), text)
            .expect("a record");
    }

    /// Waits until `part` moved past `before`.
    fn moved(&self, part: Part, before: u64) {
        let deadline = Instant::now() + COUNTED_WITHIN;
        let moved = self
            .room
            .wait(deadline, |_| (self.room.moves(part) > before).then_some(()));
        assert!(moved.is_some(), "{part:?} did not move past {before}");
    }
}

/// A process that runs until it is ended.
fn process() -> Child {
    Command::new("sleep").arg("600").spawn().expect("a process")
}

/// The end of a process of the tests.
trait Ends {
    fn end(self);
}

impl Ends for Child {
    fn end(mut self) {
        self.kill().expect("an end");
        self.wait().expect("an exit");
    }
}

#[test]
fn a_write_to_the_store_moves_it_also_once_its_journal_starts_anew() {
    let company = Company::open();
    let moves = company.follow();
    assert_eq!(
        company.room.moves(Part::Store),
        0,
        "what stood before the start is no change"
    );
    company.write("T-0002");
    company.moved(Part::Store, 0);

    let before = company.room.moves(Part::Store);
    let anew = company.home.path().join("store/anew");
    fs::write(&anew, "T-0003\n").expect("a journal");
    fs::rename(&anew, company.journal()).expect("a journal in its place");
    company.moved(Part::Store, before);

    let before = company.room.moves(Part::Store);
    company.write("T-0004");
    company.moved(Part::Store, before);
    drop(moves);
}

#[test]
fn a_list_taken_away_and_written_anew_moves_what_is_unnamed_each_time() {
    let company = Company::open();
    let moves = company.follow();
    fs::remove_file(company.list()).expect("no list");
    company.moved(Part::Unnamed, 0);

    let before = company.room.moves(Part::Unnamed);
    fs::write(company.list(), r#"unnamed = ["T-0008"]"#).expect("a list");
    company.moved(Part::Unnamed, before);
    drop(moves);
}

/// Break: leave the quiet file out of the followed files.
#[test]
fn a_machine_that_goes_quiet_and_back_moves_quiet_each_time() {
    let company = Company::open();
    let moves = company.follow();
    fs::write(company.quiet(), "").expect("a quiet machine");
    company.moved(Part::Quiet, 0);

    let before = company.room.moves(Part::Quiet);
    fs::remove_file(company.quiet()).expect("full speed");
    company.moved(Part::Quiet, before);
    drop(moves);
}

#[test]
fn a_session_moves_the_staff_as_it_starts_turns_and_is_killed() {
    let company = Company::open();
    let moves = company.follow();
    let session = process();
    company.record(&session, "idle", 1);
    company.moved(Part::Staff, 0);

    let before = company.room.moves(Part::Staff);
    company.record(&session, "busy", 2);
    company.moved(Part::Staff, before);

    let before = company.room.moves(Part::Staff);
    session.end();
    company.moved(Part::Staff, before);
    drop(moves);
}

/// Claude Code makes the record's file and then writes it. The store's write says that the follower saw it empty. Break:
/// take the sessions from the records that read alone.
#[test]
fn a_session_whose_record_is_seen_before_it_is_written_moves_the_staff() {
    let company = Company::open();
    let moves = company.follow();
    let session = process();
    let record = company
        .home
        .path()
        .join(format!("sessions/{}.json", session.id()));
    fs::write(record, "").expect("an empty record");
    company.write("T-0002");
    company.moved(Part::Store, 0);
    company.record(&session, "idle", 1);
    company.moved(Part::Staff, 0);
    session.end();
    drop(moves);
}

/// The store's write says that the follower saw the record empty. Break: take a session whose record does not read for one
/// that ended.
#[test]
fn a_record_emptied_to_be_written_anew_moves_nothing() {
    let company = Company::open();
    let session = process();
    company.record(&session, "busy", 1);
    let moves = company.follow();
    let record = company
        .home
        .path()
        .join(format!("sessions/{}.json", session.id()));
    fs::write(record, "").expect("an empty record");
    company.write("T-0002");
    company.moved(Part::Store, 0);
    drop(moves);
    assert_eq!(company.room.moves(Part::Staff), 0);
    session.end();
}

/// The store's write after the record's is what says that the follower heard both.
#[test]
fn a_record_written_again_in_the_same_state_moves_nothing() {
    let company = Company::open();
    let session = process();
    company.record(&session, "busy", 1);
    let moves = company.follow();
    company.record(&session, "busy", 2);
    company.write("T-0002");
    company.moved(Part::Store, 0);
    drop(moves);
    assert_eq!(company.room.moves(Part::Staff), 0);
    session.end();
}

#[test]
fn the_room_knows_once_the_changes_are_heard_no_more() {
    let company = Company::open();
    let moves = company.follow();
    assert!(!company.room.deaf());
    drop(moves);
    assert!(company.room.deaf());
}

/// A daemon whose log does not open ends all the same. Break: have `Room::wake` wait for the open.
#[test]
fn the_follower_ends_in_a_room_that_never_opened() {
    let company = Company {
        room: Arc::new(Room::opening()),
        ..Company::open()
    };
    let (ended, end) = mpsc::channel();
    let moves = company.follow();
    thread::spawn(move || {
        drop(moves);
        ended.send(()).expect("a listener");
    });
    assert_eq!(end.recv_timeout(COUNTED_WITHIN), Ok(()));
}
