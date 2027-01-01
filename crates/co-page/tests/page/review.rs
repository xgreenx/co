//! `page.review` and the same code for `page.work` of a review: whose chat it tells, what it leaves out, and when it tells none.

use std::{
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    At,
    Build,
    ChangeId,
    MANAGER,
    Refusal,
    WATCHER,
    daemon::Serves as _,
};
use co_fixtures::tasks::{
    assigned,
    numbered,
};
use co_messages::messages::{
    mailroom::Mailroom,
    record::{
        MessageId,
        Record,
        Sent,
    },
};
use co_page::{
    review::{
        Chat as OlderChat,
        Review,
        Reviews,
    },
    work::{
        Ask,
        Chat,
        Doing,
        Lain,
        LastRead,
        Lie,
        Lies,
        OfReview,
        Seats,
        Shown,
        Stands,
        TakenSeat,
        Why,
        Work,
        WorkRoute,
        Works,
    },
};
use co_shown::Passage;
use co_store::{
    action::Action,
    log::LogRow as _,
    roster::{
        Began,
        Change,
        FOLDER,
        Holds,
        Roster,
    },
    store::CURRENT,
};

use crate::day::{
    HIDDEN,
    OPEN,
    Page,
    at,
    created,
    verdict,
};

pub(crate) const REV: &str = "local_rev";
const CONVERSATION: &str = "01234567-89ab-4cde-8f01-23456789abcd";
/// The second at which the seat was taken.
const TAKEN: u32 = 3600;
/// A text the page never shows, as it holds a mail address.
pub(crate) const SECRET: &str = "Write to ada@example.org.";
const CALL: &str = "Please review https://github.com/acme/shop/pull/9 for T-0001.";

/// The seats at each look, the last of them at every later one; none for a look before the daemon knows any.
struct Looks(Mutex<Vec<Option<Vec<TakenSeat>>>>);

impl Seats for Looks {
    fn taken(&self) -> Result<Vec<TakenSeat>, Refusal> {
        let mut looks = self.0.lock().expect("the looks");
        let look = match looks.len() {
            1 => looks[0].clone(),
            _ => looks.remove(0),
        };
        look.ok_or_else(|| Refusal::new("not looked at yet"))
    }
}

/// Where each look finds the one conversation, the last answer at every later look; where the staff log has it, if none is set.
pub(crate) struct Found {
    pub(crate) file: PathBuf,
    pub(crate) looks: Mutex<Vec<Result<Lie, &'static str>>>,
}

impl Found {
    /// It lies there as the file `inode`, which began at `began`, in the chat of `session` where that `runs` it.
    pub(crate) fn lain(
        &self,
        (inode, began): (u64, Option<At>),
        session: &str,
        runs: bool,
    ) -> Lie {
        Lie::Here(Lain {
            file: self.file.clone(),
            inode,
            session: session.into(),
            runs: began.filter(|_| runs),
            laid: None,
            began,
        })
    }
}

impl Lies for Found {
    fn of(&self, roster: &Roster, names: &[Action]) -> Result<Lie, Refusal> {
        let mut looks = self.looks.lock().expect("the looks");
        let look = match looks.len() {
            0 | 1 => looks.first().cloned(),
            _ => Some(looks.remove(0)),
        };
        if let Some(look) = look {
            return look.map_err(Refusal::new);
        }
        let begun = names.iter().find_map(|name| {
            let session = roster.last_in(name)?;
            (roster.begun_for(session) == Some(name)).then_some((name, session))
        });
        Ok(match begun {
            None => Lie::WithOthers,
            Some(_) if !self.file.exists() => Lie::Gone,
            Some((name, session)) => self.lain((1, roster.began(name)), session, true),
        })
    }
}

fn seat() -> TakenSeat {
    TakenSeat {
        change: OPEN.parse().expect("a link"),
        task: "T-0001".into(),
        to: REV.into(),
        name: Some("rev-1".into()),
        since: at(TAKEN),
        text: CALL.into(),
    }
}

/// A company in which rev-1 has the seat of [`OPEN`] in T-0001, in a conversation that was begun for it.
pub(crate) struct Desk {
    pub(crate) page: Page,
    pub(crate) works: Works,
    pub(crate) found: Arc<Found>,
}

impl Desk {
    pub(crate) fn open() -> Desk {
        let page = Page::open();
        let reviewer = || assigned("reviewer", REV, "rev-1");
        page.log("T-0001", 1, "local_manager", reviewer());
        page.log("T-0004", 0, "local_manager", created());
        page.log("T-0004", 1, "local_manager", reviewer());
        let found = Arc::new(Found {
            file: page.home.path().join(format!("{CONVERSATION}.jsonl")),
            looks: Mutex::default(),
        });
        let works = Works {
            seats: Arc::new(Looks(Mutex::new(vec![Some(vec![seat()])]))),
            lies: found.clone(),
            staff: Arc::clone(&page.days.staff),
            room: page.room(Vec::new()),
            screens: Arc::clone(&page.days.screens),
            build: Build::at(page.home.path().join("build")),
            read: LastRead::default(),
        };
        let desk = Desk { page, works, found };
        desk.runs(REV, &["reviewer/review/acme/shop#9"]);
        desk.write("");
        desk
    }

    /// The chat of `member` runs the conversation, which the daemon began for these `actions`.
    pub(crate) fn runs(&self, member: &str, actions: &[&str]) {
        let began = Change::Began(Began {
            at: at(1),
            session: member.into(),
            conversation: CONVERSATION.into(),
            empty: true,
        });
        let actions = actions.iter().map(|one| one.parse().expect("an action"));
        let holds = Change::Holds(Holds {
            at: at(1),
            session: member.into(),
            conversation: CONVERSATION.into(),
            actions: actions.collect(),
            begun: true,
            given: Vec::new(),
        });
        self.logs(began);
        self.logs(holds);
    }

    /// A line of the staff log.
    pub(crate) fn logs(&self, change: Change) {
        let folder = self.page.home.path().join("tasks").join(FOLDER);
        fs::create_dir_all(&folder).expect("the staff's folder");
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(folder.join(CURRENT));
        writeln!(log.expect("the log"), "{}", change.line().expect("a line"))
            .expect("a line in the log");
    }

    fn write(&self, text: &str) {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.found.file);
        file.expect("the transcript")
            .write_all(text.as_bytes())
            .expect("it grows");
    }

    /// The reader's block, written at `second`.
    pub(crate) fn did(&self, second: u32, block: &str) {
        let at = at(second).to_string().replace("+00:00", ".000Z");
        self.write(&format!(
            "{{\"type\":\"assistant\",\"timestamp\":\"{at}\",\"message\":{{\"model\":\"claude-opus-5-6\",\"content\":[{block}]}}}}\n"
        ));
    }

    pub(crate) fn says(&self, second: u32, text: &str) {
        self.did(second, &format!(r#"{{"type":"text","text":"{text}"}}"#));
    }

    /// An ask to the reader.
    fn asked(&self, second: u32, by: &str, text: &str) {
        self.sends(second, by, text, |_| {});
    }

    /// A message to the reader, as `changed`.
    pub(crate) fn sends(
        &self,
        second: u32,
        by: &str,
        text: &str,
        changed: impl Fn(&mut Sent),
    ) -> MessageId {
        let mut sent = Sent {
            id: self.works.room.read(Mailroom::next_id),
            at: at(second),
            sender: by.into(),
            name: by.into(),
            to: vec![REV.into()],
            address: REV.into(),
            text: text.into(),
            meeting: None,
            notice: false,
            no_deadline: false,
            answer: false,
            reply: None,
            moved_from: None,
            about: None,
            asks_back: false,
            acts: Vec::new(),
            files: Vec::new(),
            follows: None,
            offer: false,
            wake: None,
            from: None,
            teller: None,
        };
        changed(&mut sent);
        let id = sent.id;
        let added = self.works.room.add(vec![Record::Sent(sent)]);
        added.expect("a message");
        id
    }

    /// What each look finds of the conversation.
    pub(crate) fn finds(&self, looks: Vec<Result<Lie, &'static str>>) {
        *self.found.looks.lock().expect("the looks") = looks;
    }

    fn seats(&mut self, looks: Vec<Option<Vec<TakenSeat>>>) {
        self.works.seats = Arc::new(Looks(Mutex::new(looks)));
    }

    fn answer(&self) -> Work {
        self.asks(ask()).expect("an answer")
    }

    pub(crate) fn asks(&self, ask: Ask) -> Result<Work, Refusal> {
        self.works.serve(ask)
    }

    fn chat(&self) -> Chat {
        match self.answer() {
            Work::Chat(chat) => chat,
            other => panic!("no chat: {other:?}"),
        }
    }

    /// The chat without its times.
    fn told(&self) -> Vec<Doing> {
        self.chat()
            .lines
            .into_iter()
            .map(|line| line.what)
            .collect()
    }

    pub(crate) fn shown(&self, text: &str) -> Shown {
        let screen = self.works.screens.screen().expect("the judge");
        let passage = Passage::of(text, &[], &screen, &[]);
        Shown::Text(passage.expect("a passage"))
    }

    pub(crate) fn said(&self, text: &str) -> Doing {
        Doing::Said {
            text: self.shown(text),
        }
    }
}

fn of() -> OfReview {
    OfReview {
        change: OPEN.parse().expect("a link"),
        reader: "rev-1".parse().expect("a name"),
    }
}

fn ask() -> Ask {
    Ask::Review(of())
}

/// Breaks: show a held text; show a message about other work; tell the call twice, or a line from before the seat.
#[test]
fn the_chat_is_the_call_what_was_asked_and_what_was_done() {
    let desk = Desk::open();
    desk.says(TAKEN - 60, "Another review.");
    desk.asked(TAKEN - 60, "dev-1", "An older one of T-0001.");
    desk.asked(TAKEN, WATCHER, CALL);
    desk.says(TAKEN + 1, "I read it.");
    desk.did(
        TAKEN + 2,
        r#"{"type":"tool_use","name":"Bash","input":{"command":"ls","description":"List it"}}"#,
    );
    desk.did(
        TAKEN + 3,
        r#"{"type":"tool_use","name":"Read","input":{"file_path":"/a/cart.rs"}}"#,
    );
    desk.asked(TAKEN + 4, "dev-1", "Is T-0001 right?");
    desk.asked(TAKEN + 5, "dev-2", "How is T-0002?");
    desk.asked(
        TAKEN + 6,
        "dev-2",
        "And https://github.com/acme/shop/pull/99?",
    );
    desk.says(TAKEN + 7, SECRET);
    desk.write("{\"type\":\"assistant\",\"message\":\"ada@example.org\"}\n");

    let by = |name: &str, text: Option<&str>| Doing::Asked {
        by: desk.shown(name),
        text: text.map(|text| desk.shown(text)),
    };
    assert_eq!(
        desk.told(),
        [
            by(WATCHER, Some(CALL)),
            desk.said("I read it."),
            Doing::Ran {
                text: Some(desk.shown("List it"))
            },
            Doing::Read {
                file: desk.shown("cart.rs")
            },
            by("dev-1", Some("Is T-0001 right?")),
            by("dev-2", None),
            by("dev-2", None),
            Doing::Said { text: Shown::Held },
        ]
    );
    let chat = desk.chat();
    assert_eq!((chat.more, chat.broken), (false, 1));
    assert_eq!(chat.lines[1].at, at(TAKEN + 1));
}

/// Break: judge a line without the text before it, or let a line that has none come between.
#[test]
fn a_hidden_name_split_over_two_lines_is_held() {
    let desk = Desk::open();
    desk.says(TAKEN + 1, "It is in T-0004.");
    desk.did(TAKEN + 2, r#"{"type":"tool_use","name":"Grep","input":{}}"#);
    desk.says(TAKEN + 3, "Prices");
    assert_eq!(
        desk.told()[1..],
        [
            desk.said("It is in T-0004."),
            Doing::Searched,
            Doing::Said { text: Shown::Held },
        ]
    );
}

/// Breaks: show the oldest lines; judge the first one shown without the one left out before it.
#[test]
fn only_the_newest_lines_are_shown() {
    let desk = Desk::open();
    desk.says(TAKEN + 1, "First.");
    desk.says(TAKEN + 1, "It is in T-0004.");
    desk.says(TAKEN + 2, "Prices");
    for n in 1..WorkRoute::MOST {
        desk.says(TAKEN + 3, &format!("Line {n}."));
    }
    let chat = desk.chat();
    assert!(chat.more);
    assert_eq!(chat.lines.len(), WorkRoute::MOST);
    assert_eq!(chat.lines[0].what, Doing::Said { text: Shown::Held });
    assert_eq!(chat.lines[1].what, desk.said("Line 1."));
}

/// Break: tell of the newest lines alone that there are earlier ones.
#[test]
fn a_session_that_began_anew_under_the_seat_has_earlier_lines() {
    let desk = Desk::open();
    desk.says(TAKEN + 3, "I read it again.");
    assert!(!desk.chat().more);
    let anew = desk.found.lain((1, Some(at(TAKEN + 2))), REV, true);
    desk.finds(vec![Ok(anew)]);
    let chat = desk.chat();
    assert!(chat.more);
    assert_eq!(
        chat.lines.last().map(|line| &line.what),
        Some(&desk.said("I read it again."))
    );
}

/// Break: answer by the request alone, whoever has its seat.
#[test]
fn a_seat_of_another_reader_or_request_is_over() {
    let mut desk = Desk::open();
    desk.says(TAKEN + 1, "I read it.");
    let other = |change: fn(&mut TakenSeat)| {
        let mut seat = seat();
        change(&mut seat);
        Some(vec![seat])
    };
    for seats in [
        Some(Vec::new()),
        other(|seat| seat.name = Some("rev-2".into())),
        other(|seat| seat.change = HIDDEN.parse().expect("a link")),
    ] {
        desk.seats(vec![seats]);
        assert_eq!(desk.answer(), Work::Over);
    }
    desk.seats(vec![None]);
    desk.asks(ask()).expect_err("no seat is known yet");
}

/// Breaks: tell another time than the seat's own; or show the lines since a time that the seat has no more.
#[test]
fn the_chat_begins_when_the_seat_was_taken() {
    let mut desk = Desk::open();
    desk.says(TAKEN + 1, "I read it.");
    desk.says(TAKEN + 9, "It holds.");
    let later = TakenSeat {
        since: at(TAKEN + 5),
        ..seat()
    };
    desk.seats(vec![Some(vec![later.clone()])]);
    let chat = desk.chat();
    assert_eq!(chat.since, Some(at(TAKEN + 5)));
    let said: Vec<_> = chat
        .lines
        .into_iter()
        .skip(1)
        .map(|line| line.what)
        .collect();
    assert_eq!(said, [desk.said("It holds.")]);

    desk.seats(vec![Some(vec![seat()]), Some(vec![later])]);
    let refused = desk.asks(ask()).expect_err("the time moved");
    assert!(refused.to_string().contains("ask again"), "{refused}");
}

/// Break: look at the seats only before the session is read.
#[test]
fn a_seat_that_goes_during_the_read_counts() {
    let mut desk = Desk::open();
    desk.says(TAKEN + 1, "I read it.");
    desk.seats(vec![Some(vec![seat()]), Some(Vec::new())]);
    assert_eq!(desk.answer(), Work::Over);
}

/// Breaks: forget a call or a colleague's ask that the reader may still have had with the seat; or count a notice, the
/// watcher's offer too.
#[test]
fn a_call_for_hidden_work_hides_the_chat() {
    let call = format!("Please review {HIDDEN}.");
    for (second, by, notice) in [
        (1, WATCHER, false),
        (1, "dev-1", false),
        (TAKEN + 1, WATCHER, false),
        (TAKEN + 1, "dev-1", false),
        (TAKEN + 1, WATCHER, true),
        (TAKEN + 1, "dev-1", true),
    ] {
        let desk = Desk::open();
        desk.sends(second, by, &call, |sent| sent.notice = notice);
        let answer = desk.answer();
        assert_eq!(
            matches!(answer, Work::Chat(_)),
            notice,
            "{by} at {second}: {answer:?}"
        );
    }
}

/// Breaks: count an ask that the reader's answer or verdict ended before the seat; or let one after it end the ask.
#[test]
fn an_ask_that_ended_before_the_seat_hides_nothing() {
    let call = format!("Please review {HIDDEN}.");
    for (second, shown) in [(TAKEN - 1, true), (TAKEN + 1, false)] {
        let desk = Desk::open();
        let id = desk.sends(TAKEN - 60, "dev-1", &call, |_| {});
        desk.sends(second, REV, "Done.", |sent| {
            sent.to = vec!["dev-1".into()];
            (sent.answer, sent.reply) = (true, Some(id));
        });
        assert_eq!(matches!(desk.answer(), Work::Chat(_)), shown, "{second}");
    }
    for (judged, shown) in [(HIDDEN, true), (OPEN, false)] {
        let desk = Desk::open();
        desk.asked(TAKEN - 60, WATCHER, &call);
        desk.page
            .log("T-0008", TAKEN - 1, REV, verdict(judged).into());
        assert_eq!(matches!(desk.answer(), Work::Chat(_)), shown, "{judged}");
    }
}

/// Break: judge the first line shown by the line before it alone, which may have no text.
#[test]
fn a_split_name_whose_first_half_left_the_window_is_held() {
    let desk = Desk::open();
    desk.says(TAKEN + 1, "It is in T-0004.");
    desk.did(TAKEN + 2, r#"{"type":"tool_use","name":"Grep","input":{}}"#);
    desk.says(TAKEN + 3, "Prices");
    for n in 1..WorkRoute::MOST {
        desk.says(TAKEN + 4, &format!("Line {n}."));
    }
    assert_eq!(desk.chat().lines[0].what, Doing::Said { text: Shown::Held });
}

/// Breaks: leave out what the reader wrote in a hidden task; count a colleague's.
#[test]
fn hidden_work_in_the_tasks_hides_the_chat() {
    let wrote = |second, session: &str| {
        let desk = Desk::open();
        let body = verdict(HIDDEN).into();
        desk.page.log("T-0008", second, session, body);
        desk.answer()
    };
    assert_eq!(wrote(TAKEN + 1, REV), Work::NotShown(Why::Hidden));
    assert!(matches!(wrote(TAKEN + 1, "local_dev"), Work::Chat(_)));
    assert!(matches!(wrote(TAKEN - 1, REV), Work::Chat(_)));
}

/// Break: take a session that cannot be read for one in which nothing was done.
#[test]
fn a_session_without_a_transcript_is_not_shown() {
    let desk = Desk::open();
    assert!(matches!(desk.answer(), Work::Chat(_)));
    fs::remove_file(&desk.found.file).expect("it goes");
    assert_eq!(desk.answer(), Work::NotShown(Why::Unread));
}

/// Break: look for a session called as the role.
#[test]
fn a_seat_asked_of_the_manager_is_its_holder_s() {
    let mut desk = Desk::open();
    desk.runs("local_manager", &["reviewer/review/acme/shop#9"]);
    desk.says(TAKEN + 1, "I read it.");
    let asked = TakenSeat {
        to: MANAGER.into(),
        ..seat()
    };
    desk.seats(vec![Some(vec![asked])]);
    assert_eq!(desk.told()[1..], [desk.said("I read it.")]);
}

/// Break: show a page of before another answer than the new one, or a reason that it does not know.
#[test]
fn the_older_route_answers_by_the_same_code() {
    let desk = Desk::open();
    desk.says(TAKEN + 1, "I read it.");
    let Work::Chat(new) = desk.answer() else {
        panic!("no chat");
    };
    assert_eq!(
        (new.who.as_str(), &new.stands),
        ("rev-1", &Stands::Runs(at(1)))
    );
    let Desk { page, works, found } = desk;
    let older = Reviews(Arc::new(works));
    let chat = OlderChat {
        since: at(TAKEN),
        lines: new.lines,
        more: false,
        broken: 0,
    };
    assert_eq!(older.serve(of()).expect("an answer"), Review::Chat(chat));
    *found.looks.lock().expect("the looks") = vec![Ok(Lie::WithOthers)];
    assert_eq!(older.serve(of()).expect("an answer"), Review::NotShown);
    drop(page);
}

/// The review was taken while the change had a number alone. Break: look for its conversation by the request's link.
#[test]
fn a_review_that_was_taken_by_the_change_s_number_is_found() {
    let desk = Desk::open();
    for body in numbered(OPEN) {
        desk.page.log("T-0001", 2, "local_dev", body);
    }
    let number = ChangeId::after(0);
    desk.runs(REV, &[&format!("reviewer/review/{number}")]);
    desk.says(TAKEN + 1, "I read it.");
    assert_eq!(desk.told()[1..], [desk.said("I read it.")]);
}
