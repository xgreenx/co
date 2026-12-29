//! Asks their readers' own writes take: which write counts, whose, since when, and what the sender and the reader see.

use std::sync::Arc;

use co_core::{
    At,
    Body,
    CompanySession,
    Decision,
    Finished,
    PrLinked,
    Verdict,
    WATCHER,
};
use co_fixtures::tasks::{
    URL,
    numbered,
    pull,
    session,
    subject,
    verdict_of,
};
use co_messages::{
    answer::{
        Answer,
        Asking,
    },
    messages::{
        record::{
            MessageId,
            Read,
            Record,
            Sent,
            Switch,
        },
        room::Room,
    },
    msg::{
        acted::Named,
        delivered::Deliveries,
        reads::Reading,
        taken::Takers as _,
    },
    queue::{
        Item,
        OpenRoute,
    },
};
use co_watch::{
    acted::Acted,
    duty::Passed,
};

use crate::duties::Desk;

/// The staffed task (co-fixtures' `TaskFolder::staffed`), whose [`AUTHOR`] linked PR 9.
const TASK: &str = "T-0001";
const AUTHOR: &str = "local_developer";
const READER: &str = "local_peer";
const OTHER: &str = "local_architect";
const LEAD: &str = "local_team-lead";
/// A second pull request.
const SECOND: &str = "https://github.com/xgreenx/co/pull/10";
/// When the ask is sent and read.
const READ: &str = "2026-12-17T12:00:00Z";
/// When a write after it lands.
const LATER: &str = "2026-12-17T12:05:00Z";

/// A desk, and the duty over its room and tasks.
struct Asks {
    desk: Desk,
    duty: Acted,
}

impl Asks {
    fn new() -> Asks {
        let desk = Desk::new();
        for (member, role) in [
            (AUTHOR, "developer"),
            (READER, "developer"),
            (OTHER, "architect"),
            (LEAD, "team-lead"),
        ] {
            desk.hire(member, &member.replace("local_", "dry-"), role);
        }
        let duty = Acted {
            sends: desk.duties.sends.clone(),
            staff: Arc::clone(&desk.staff),
        };
        let asks = Asks { desk, duty };
        asks.at(READ);
        let gate = Switch {
            at: asks.now(),
            by: LEAD.into(),
        };
        asks.room().add(vec![Record::Gated(gate)]).unwrap();
        asks
    }

    fn room(&self) -> &Arc<Room> {
        &self.desk.room
    }

    fn now(&self) -> At {
        self.desk.duties.clock.now().into()
    }

    /// Moves the clocks of the daemon and of the store.
    fn at(&self, now: &str) {
        self.desk.at(now);
        self.desk.tasks.clock().set(now.parse().unwrap());
    }

    /// `sender`'s ask to [`READER`], as `as_sent` makes it; unread.
    fn ask(&self, sender: &str, text: &str, as_sent: impl Fn(Sent) -> Sent) -> MessageId {
        let id = self.room().read(|mailroom| mailroom.next_id());
        let ask = Sent {
            id,
            at: self.now(),
            sender: sender.into(),
            name: sender.replace("local_", "dry-"),
            to: vec![READER.into()],
            address: "dry-peer".into(),
            text: text.into(),
            meeting: None,
            notice: false,
            no_deadline: false,
            answer: false,
            reply: None,
            moved_from: None,
            asks_back: false,
            files: Vec::new(),
            follows: None,
            offer: false,
            wake: None,
            about: None,
            teller: None,
        };
        self.room().add(vec![Record::Sent(as_sent(ask))]).unwrap();
        id
    }

    fn reads(&self, id: MessageId) {
        let read = Read {
            id,
            reader: READER.into(),
            at: self.now(),
        };
        self.room().add(vec![Record::Read(read)]).unwrap();
    }

    /// The lead's ask with the words `text`, read at once.
    fn asked(&self, text: &str) -> MessageId {
        let id = self.ask(LEAD, text, |sent| sent);
        self.reads(id);
        id
    }

    fn writes(&self, member: &str, body: impl Into<Body>) {
        self.desk
            .tasks
            .append(TASK, &session(member), body.into(), None)
            .unwrap();
    }

    /// `member`'s approve of the request at `url`.
    fn judges(&self, member: &str, url: &str) {
        let verdict = Verdict {
            subject: subject(url).into(),
            ..verdict_of("developer", Decision::Approve)
        };
        self.writes(member, verdict);
    }

    /// A turn of the duty, then the reader's open asks.
    fn open(&mut self) -> Vec<MessageId> {
        let passed = Arc::clone(&self.desk.duties).turn(&mut self.duty);
        assert_eq!(passed, Passed::Told(Vec::new()), "it tells nobody");
        self.room().read(|mailroom| {
            let queue = mailroom.inbox(READER).queue();
            queue.map(|sent| sent.id).collect()
        })
    }

    fn reading(&self) -> Reading {
        let state = self.desk.tasks.root();
        Reading {
            room: Arc::clone(self.room()),
            staff: Arc::clone(&self.desk.staff) as Arc<_>,
            owing: Arc::clone(&self.desk.staff) as Arc<_>,
            deliveries: Arc::new(Deliveries::open(
                state.join("delivered.json"),
                state.join("projects"),
            )),
            clock: Arc::clone(&self.desk.duties.sends.clock),
        }
    }

    /// The marks `member` is shown, as `co next` prints them.
    fn marks(&self, member: &str) -> Vec<String> {
        let marks = self.reading().taken(member).unwrap();
        marks
            .iter()
            .map(|mark| format!("{} {mark}", mark.by))
            .collect()
    }

    /// What `co next` names as left of the reader's asks.
    fn left(&self) -> Vec<Vec<Named>> {
        let member: CompanySession = READER.parse().unwrap();
        let asking = Asking {
            name: "dry-peer".parse().unwrap(),
            member: member.clone(),
            session: member,
        };
        let items = Answer::<OpenRoute>::answer(&self.reading(), &asking, ()).unwrap();
        items
            .into_iter()
            .filter_map(|item| match item {
                Item::Ask { left, .. } => Some(left),
                _ => None,
            })
            .collect()
    }
}

fn linked(url: &str) -> PrLinked {
    PrLinked {
        url: pull(url).into(),
        author: String::new(),
    }
}

/// Breaks: count a read as an act; leave the act out of the mark.
#[test]
fn a_read_leaves_an_ask_open_and_its_reader_s_verdict_takes_it() {
    let mut asks = Asks::new();
    let ask = asks.asked(&format!("Look at the menu of {URL}, please."));
    asks.at(LATER);
    assert_eq!(asks.open(), [ask]);
    asks.judges(READER, URL);
    assert_eq!(asks.open(), []);
    assert_eq!(
        asks.marks(LEAD),
        [format!("dry-peer {ask} by the verdict on {URL}")]
    );
}

/// Break: leave the member out of the comparison.
#[test]
fn a_write_of_somebody_else_leaves_it_open() {
    let mut asks = Asks::new();
    let ask = asks.asked(&format!("Look at {URL}."));
    asks.at(LATER);
    asks.judges(OTHER, URL);
    assert_eq!(asks.open(), [ask]);
}

/// Break: count every act the store holds. An unread ask reached nobody, so a write beside it counts for nothing.
#[test]
fn a_write_from_before_the_reader_had_it_leaves_it_open() {
    let mut asks = Asks::new();
    asks.judges(READER, URL);
    let ask = asks.ask(LEAD, &format!("Look at {URL} again."), |sent| sent);
    assert_eq!(asks.open(), [ask]);
    asks.at(LATER);
    asks.reads(ask);
    assert_eq!(asks.open(), [ask]);
}

/// Breaks: take the ask at its first act; name what is left before any act.
#[test]
fn an_ask_that_names_two_things_waits_for_both_and_says_which_is_left() {
    let mut asks = Asks::new();
    let ask = asks.asked(&format!("Look at {URL}, then end {TASK}/Menu."));
    asks.at(LATER);
    assert_eq!(asks.left(), [Vec::new()]);
    asks.judges(READER, URL);
    assert_eq!(asks.open(), [ask]);
    let menu = Named::Row(format!("{TASK}/Menu").parse().unwrap());
    assert_eq!(asks.left(), [vec![menu]]);
    asks.writes(
        READER,
        Finished {
            row: "Menu".into(),
            results: Vec::new(),
            dropped: None,
            seen: None,
            parts: Vec::new(),
            met: Vec::new(),
            beside: None,
        },
    );
    assert_eq!(asks.open(), []);
    assert_eq!(
        asks.marks(LEAD),
        [format!(
            "dry-peer {ask} by the verdict on {URL} and the end of {TASK}/Menu"
        )]
    );
}

/// Breaks: keep the name alone that the store wrote; or take the ask of one change by a write on another.
#[test]
fn a_verdict_on_a_change_takes_an_ask_by_each_of_its_names() {
    let mut asks = Asks::new();
    asks.desk.tasks.numbers(TASK, OTHER);
    let linked = asks.asked(&format!("Look at {URL}."));
    let numbered = asks.asked("Look at C-0001.");
    let second = asks.asked("Look at C-0002.");
    asks.at(LATER);
    assert_eq!(asks.open(), [linked, numbered, second]);
    asks.judges(READER, URL);
    assert_eq!(asks.open(), [second]);
}

/// Breaks, each in turn: drop `wants_words`, the owner's word or a chat's ask from what waits for words; or drop the
/// watcher, whose duties take their own asks back.
#[test]
fn an_ask_for_words_and_the_watcher_s_stay_open_after_a_verdict() {
    let mut asks = Asks::new();
    let text = format!("Is the menu of {URL} the right one?");
    let words = asks.ask(LEAD, &text, |sent| Sent {
        asks_back: true,
        ..sent
    });
    let watcher = asks.ask(WATCHER, &text, |sent| Sent {
        asks_back: true,
        ..sent
    });
    let owner = asks.ask("W-0001", &text, |sent| sent);
    let chat = asks.ask("S-0001", &text, |sent| sent);
    for ask in [words, watcher, owner, chat] {
        asks.reads(ask);
    }
    asks.at(LATER);
    asks.judges(READER, URL);
    assert_eq!(asks.open(), [words, watcher, owner, chat]);
}

/// `co verdict` ends such an ask and gives the author its decision. Break: drop the author from the comparison, and a
/// `changes` reaches its author as a mark.
#[test]
fn the_verdict_the_author_asked_for_is_left_to_the_command() {
    let mut asks = Asks::new();
    let ask = asks.ask(AUTHOR, &format!("Please review {URL}."), |sent| sent);
    asks.reads(ask);
    asks.at(LATER);
    asks.judges(READER, URL);
    assert_eq!(asks.open(), [ask]);
}

/// Break: count a link alone, and not one that shows a change opened before it.
#[test]
fn a_request_that_shows_a_change_takes_the_ask_to_open_it() {
    let mut asks = Asks::new();
    let [opened, shown] = numbered(SECOND);
    asks.writes(READER, opened);
    asks.asked("Open a request for C-0001.");
    asks.at(LATER);
    asks.writes(READER, shown);
    assert_eq!(asks.open(), []);
}

/// A link counts, and a message that names nothing waits for an answer.
#[test]
fn a_link_takes_an_ask_and_nothing_takes_one_that_names_nothing() {
    let mut asks = Asks::new();
    asks.asked(&format!("Open {SECOND} for the menu."));
    let plain = asks.asked("Which base does it have?");
    asks.at(LATER);
    asks.writes(READER, linked(SECOND));
    assert_eq!(asks.open(), [plain]);
}

/// Break: take a path for a row.
#[test]
fn a_file_of_a_task_is_no_row() {
    let named = |text: &str| -> Vec<String> {
        let named = Named::in_text(text);
        named.iter().map(Named::to_string).collect()
    };
    assert_eq!(
        named(
            "Take T-0001/Menu, **T-0002/C1.** and T-0002/F-parser: see T-0001/plan.md."
        ),
        ["T-0001/Menu", "T-0002/C1", "T-0002/F-parser"]
    );
    assert_eq!(
        named(".tasks/T-0001/answers/x and T-0001/answers/x"),
        [""; 0]
    );
    assert_eq!(named(&format!("{URL}, {URL}#issuecomment-1")), [URL]);
    assert_eq!(
        named("C-0001, **C-0002.** and threads/C-0003.md, C-0004.md, C-0005-notes"),
        ["C-0001", "C-0002"]
    );
}
