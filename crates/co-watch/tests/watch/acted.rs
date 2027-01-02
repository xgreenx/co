//! Asks that writes end: which write counts, whose, since when, and what the sender and the reader see. An ask from before
//! an ask said its acts, which names none, goes by what its text names.

use std::sync::Arc;

use co_core::{
    At,
    Body,
    CompanySession,
    Decision,
    Finished,
    Found,
    LookEnded,
    PrJoined,
    PrLinked,
    PrSettled,
    PrState,
    TakeSaid,
    Taken,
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
    files::Files,
    messages::{
        mailroom::{
            Mailroom,
            Runners,
        },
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
        acted::{
            AskedAct,
            Named,
        },
        decisions::LogEnd,
        delivered::Deliveries,
        reads::Reading,
        taken::Takers as _,
    },
    queue::{
        Item,
        OpenRoute,
    },
};
use co_store::order::Subtask;
use co_watch::{
    acted::Acted,
    duty::{
        Passed,
        news::Bell,
    },
    pieceasks::PieceAsks,
};

use crate::{
    calls::Rows,
    duties::Desk,
};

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
            acts: Vec::new(),
            files: Vec::new(),
            follows: None,
            offer: false,
            wake: None,
            about: None,
            from: None,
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

    /// The lead's ask for `acts`, whose words name something else, read at once.
    fn wants(&self, acts: &[AskedAct]) -> MessageId {
        let text = format!("Is {SECOND} the one of {TASK}/Stairs?");
        let id = self.ask(LEAD, &text, |sent| Sent {
            acts: acts.to_vec(),
            ..sent
        });
        self.reads(id);
        id
    }

    /// `member`'s take of the row Menu.
    fn takes(&self, member: &str) {
        let taken = Taken {
            role: "developer".into(),
            member: member.into(),
            name: member.replace("local_", "dry-"),
            row: "Menu".into(),
            repos: Vec::new(),
            word: None,
            leaves: None,
            said: TakeSaid::default(),
        };
        self.writes(member, taken);
    }

    /// `member`'s end of the row Menu, given up where `dropped` says why.
    fn ends(&self, member: &str, dropped: Option<&str>) {
        let finished = Finished {
            row: "Menu".into(),
            results: Vec::new(),
            dropped: dropped.map(str::to_owned),
            seen: None,
            parts: Vec::new(),
            met: Vec::new(),
            beside: None,
            asked: Vec::new(),
        };
        self.writes(member, finished);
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
            files: Files::beside(state),
        }
    }

    /// The lead's ask for `act` at the action `at`, which nobody works on.
    fn waits_at(&self, at: &str, act: AskedAct) -> MessageId {
        let staff_log = LogEnd {
            file: self.desk.tasks.root().join("staff/events.jsonl"),
            end: 0,
        };
        self.room().run(Runners::default(), Some(staff_log));
        self.ask(LEAD, "Please do it.", |sent| Sent {
            to: vec![at.to_owned()],
            address: at.to_owned(),
            acts: vec![act.clone()],
            ..sent
        })
    }

    /// A turn of the duty that tells of what waits at an action, whichever of the two looks first.
    fn waited(&self) {
        let mut duty = PieceAsks {
            sends: self.desk.duties.sends.clone(),
            staff: self.desk.staff.clone(),
            tasks: self.desk.staff.clone(),
            attendance: Rows::default(),
            offers: Bell::hung().0,
            next: None,
        };
        let passed = Arc::clone(&self.desk.duties).turn(&mut duty);
        assert_eq!(passed, Passed::Told(Vec::new()));
    }

    /// What the lead has not read.
    fn lead_reads(&self) -> Vec<String> {
        self.room().read(|mailroom| {
            let unread = mailroom.inbox(LEAD).unread();
            unread.map(|sent| sent.text.clone()).collect()
        })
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

/// The row Menu of [`TASK`].
fn menu() -> Subtask {
    format!("{TASK}/Menu").parse().unwrap()
}

fn verdict(url: &str) -> AskedAct {
    AskedAct::Verdict(pull(url).into())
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
    asks.ends(READER, None);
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
    let before = asks.ask(AUTHOR, &format!("Please review {URL}."), |sent| sent);
    let ask = asks.ask(AUTHOR, "Is the menu right?", |sent| Sent {
        acts: vec![verdict(URL)],
        ..sent
    });
    asks.reads(before);
    asks.reads(ask);
    asks.at(LATER);
    asks.judges(READER, URL);
    assert_eq!(asks.open(), [before, ask]);
}

/// Breaks: go by the text, and the ask ends by a verdict on the request named there; or take any write on the thing for the
/// one asked.
#[test]
fn an_ask_ends_by_the_act_it_names_whatever_its_words_are() {
    let mut asks = Asks::new();
    let judged = asks.wants(&[verdict(URL)]);
    let taken = asks.wants(&[AskedAct::Take(menu())]);
    let ended = asks.wants(&[AskedAct::End(menu())]);
    asks.at(LATER);
    asks.judges(READER, SECOND);
    asks.writes(READER, linked(URL));
    assert_eq!(asks.open(), [judged, taken, ended]);
    asks.takes(READER);
    assert_eq!(asks.open(), [judged, ended], "a take is no end");
    asks.judges(OTHER, URL);
    assert_eq!(asks.open(), [judged, ended], "another's verdict");
    asks.judges(READER, URL);
    assert_eq!(asks.open(), [ended]);
    asks.ends(OTHER, None);
    assert_eq!(asks.open(), [], "whoever ends the row");
    assert_eq!(
        asks.marks(LEAD),
        [
            format!("dry-peer {taken} by the take of {TASK}/Menu"),
            format!("dry-peer {judged} by the verdict on {URL}"),
            format!("dry-peer {ended} by the end of {TASK}/Menu"),
        ]
    );
}

/// Break: take the ask at its first act.
#[test]
fn an_ask_for_two_verdicts_names_the_one_that_is_left() {
    let mut asks = Asks::new();
    asks.writes(OTHER, linked(SECOND));
    let ask = asks.wants(&[verdict(URL), verdict(SECOND)]);
    asks.at(LATER);
    asks.judges(READER, URL);
    assert_eq!(asks.open(), [ask]);
    assert_eq!(asks.left(), [vec![Named::Request(pull(SECOND).into())]]);
    asks.judges(READER, SECOND);
    assert_eq!(asks.open(), []);
}

/// Break: take a link alone for the link asked.
#[test]
fn a_join_of_a_row_is_its_link() {
    let mut asks = Asks::new();
    let ask = asks.wants(&[AskedAct::Link(Named::Row(menu()))]);
    asks.at(LATER);
    assert_eq!(asks.open(), [ask]);
    let joined = PrJoined {
        url: pull(URL).into(),
        rows: vec!["Menu".into()],
    };
    asks.writes(READER, joined);
    assert_eq!(asks.open(), []);
}

/// Breaks, each in turn: let the ask for an act that can't come any more stay; or end it without a word of why.
#[test]
fn an_act_that_can_t_come_any_more_ends_the_ask_and_its_sender_reads_why() {
    let settled = |state| {
        move |asks: &Asks| {
            let url = pull(URL).into();
            asks.writes(OTHER, PrSettled { url, state });
        }
    };
    type Comes = Box<dyn Fn(&Asks)>;
    let cases: [(AskedAct, Comes, String); 9] = [
        (
            AskedAct::Link(Named::Request(pull(URL).into())),
            Box::new(settled(PrState::Merged)),
            format!("the link of {URL}: it merged"),
        ),
        (
            AskedAct::Link(Named::Request(pull(URL).into())),
            Box::new(settled(PrState::Closed)),
            format!("the link of {URL}: it closed unmerged"),
        ),
        (
            AskedAct::Link(Named::Row(menu())),
            Box::new(|asks| asks.takes(OTHER)),
            format!("the link of {TASK}/Menu: dry-architect took it"),
        ),
        (
            verdict(URL),
            Box::new(settled(PrState::Merged)),
            format!("the verdict on {URL}: it merged"),
        ),
        (
            verdict(URL),
            Box::new(settled(PrState::Closed)),
            format!("the verdict on {URL}: it closed unmerged"),
        ),
        (
            AskedAct::Take(menu()),
            Box::new(|asks| asks.takes(OTHER)),
            format!("the take of {TASK}/Menu: dry-architect took it"),
        ),
        (
            AskedAct::Take(menu()),
            Box::new(|asks| asks.ends(OTHER, None)),
            format!("the take of {TASK}/Menu: it ended"),
        ),
        (
            AskedAct::Link(Named::Row(menu())),
            Box::new(|asks| asks.ends(OTHER, None)),
            format!("the link of {TASK}/Menu: it ended"),
        ),
        (
            AskedAct::End(menu()),
            Box::new(|asks| asks.ends(OTHER, Some("Nobody orders it."))),
            format!("the end of {TASK}/Menu: it was given up"),
        ),
    ];
    for (act, comes, why) in cases {
        let mut asks = Asks::new();
        let ask = asks.wants(&[act]);
        asks.at(LATER);
        assert_eq!(asks.open(), [ask], "{why}");
        comes(&asks);
        assert_eq!(asks.open(), [], "{why}");
        assert_eq!(asks.marks(LEAD), [format!("dry-peer {ask} without {why}")]);
    }
}

/// Breaks: wait for the end of a row that ended before it was asked for; or take the look at it for what became of it.
#[test]
fn an_ask_for_an_end_that_came_before_it_ends_at_once() {
    for is_seen in [false, true] {
        let mut asks = Asks::new();
        asks.ends(OTHER, None);
        if is_seen {
            let seen = LookEnded {
                row: "Menu".into(),
                found: Found::Works("it rings".into()),
                shown: Vec::new(),
                unsaid: Vec::new(),
            };
            asks.writes(READER, seen);
        }
        asks.at(LATER);
        let ask = asks.wants(&[AskedAct::End(menu())]);
        assert_eq!(asks.open(), [], "{is_seen}");
        let said = format!("dry-peer {ask} without the end of {TASK}/Menu: it ended");
        assert_eq!(asks.marks(LEAD), [said]);
    }
}

/// Breaks: wait for the take of a row that its reader held before the ask; or end the ask to link a row that somebody else
/// held by then, which whoever holds the request may do.
#[test]
fn an_ask_about_a_row_that_was_taken_before_it_ends_only_where_its_act_can_t_come() {
    let mut asks = Asks::new();
    asks.takes(READER);
    asks.at(LATER);
    let ask = asks.wants(&[AskedAct::Take(menu())]);
    assert_eq!(asks.open(), []);
    let said =
        format!("dry-peer {ask} without the take of {TASK}/Menu: it was taken before");
    assert_eq!(asks.marks(LEAD), [said]);

    let mut asks = Asks::new();
    asks.takes(OTHER);
    asks.at(LATER);
    let ask = asks.wants(&[AskedAct::Link(Named::Row(menu()))]);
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

/// Break: tell its sender that nobody answered, because the end took the row from who worked on it.
#[test]
fn an_ask_at_a_row_for_its_end_is_ended_by_it_whichever_duty_looks_first() {
    for waits_first in [true, false] {
        let mut asks = Asks::new();
        asks.takes(READER);
        let row = format!("{TASK}/Menu").parse::<Subtask>().unwrap();
        let at = format!("developer/work/{row}");
        asks.waits_at(&at, AskedAct::End(row));
        asks.at(LATER);
        asks.ends(READER, None);
        if waits_first {
            asks.waited();
        }
        asks.open();
        asks.waited();
        assert_eq!(asks.marks(LEAD).len(), 1, "{waits_first}");
        assert_eq!(asks.lead_reads(), Vec::<String>::new(), "{waits_first}");
    }
}

/// Break: take the verdict of any role for the one that the ask waits for.
#[test]
fn an_ask_at_a_review_is_ended_by_a_verdict_of_its_role_alone() {
    let mut asks = Asks::new();
    let at = "developer/review/xgreenx/co#9";
    let id = asks.waits_at(at, AskedAct::Verdict(pull(URL).into()));
    asks.at(LATER);
    let verdict = verdict_of("architect", Decision::Approve);
    asks.writes(OTHER, verdict);
    asks.open();
    let waits = || {
        let ids = |mailroom: &Mailroom| {
            let unrun = mailroom.unrun().into_iter();
            unrun.map(|(_, sent)| sent.id).collect::<Vec<_>>()
        };
        asks.room().read(ids)
    };
    assert_eq!(waits(), [id]);
    asks.judges(READER, URL);
    asks.open();
    let marks = asks.marks(LEAD);
    assert_eq!(marks.len(), 1, "{marks:?}");
}
