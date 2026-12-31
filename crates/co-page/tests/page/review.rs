//! `page.review`: whose chat it tells, what it leaves out, and when it tells none.

use std::{
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Build,
    Finished,
    MANAGER,
    Refusal,
    WATCHER,
    daemon::Serves as _,
};
use co_fixtures::tasks::assigned;
use co_messages::messages::{
    mailroom::Mailroom,
    record::{
        MessageId,
        Record,
        Sent,
    },
};
use co_page::review::{
    Ask,
    Chat,
    Doing,
    Review,
    ReviewRoute,
    Reviews,
    Seats,
    Shown,
    TakenSeat,
};
use co_shown::Passage;
use co_store::{
    log::LogRow as _,
    roster::{
        Began,
        Change,
        FOLDER,
    },
    store::CURRENT,
};

use crate::day::{
    HIDDEN,
    OPEN,
    Page,
    at,
    created,
    taken,
    verdict,
};

const REV: &str = "local_rev";
const CONVERSATION: &str = "01234567-89ab-4cde-8f01-23456789abcd";
/// The second at which the seat was taken.
const TAKEN: u32 = 3600;
/// A text the page never shows, as it holds a mail address.
const SECRET: &str = "Write to ada@example.org.";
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

/// A company in which rev-1 has the seat of [`OPEN`] in T-0001.
struct Desk {
    page: Page,
    reviews: Reviews,
}

impl Desk {
    fn open() -> Desk {
        let page = Page::open();
        let reviewer = || assigned("reviewer", REV, "rev-1");
        page.log("T-0001", 1, "local_manager", reviewer());
        page.log("T-0004", 0, "local_manager", created());
        page.log("T-0004", 1, "local_manager", reviewer());
        let projects = page.home.path().join("projects");
        fs::create_dir_all(projects.join("shop")).expect("a project");
        let reviews = Reviews {
            seats: Arc::new(Looks(Mutex::new(vec![Some(vec![seat()])]))),
            staff: Arc::clone(&page.days.staff),
            room: page.room(Vec::new()),
            screens: Arc::clone(&page.days.screens),
            build: Build::at(page.home.path().join("build")),
            projects,
        };
        let desk = Desk { page, reviews };
        desk.runs(REV);
        desk.write("");
        desk
    }

    /// The session of `member` runs the conversation.
    fn runs(&self, member: &str) {
        self.begins(member, 1);
    }

    /// It began the conversation, empty, at `second`.
    fn begins(&self, member: &str, second: u32) {
        let began = Change::Began(Began {
            at: at(second),
            session: member.into(),
            conversation: CONVERSATION.into(),
            empty: true,
        });
        let folder = self.page.home.path().join("tasks").join(FOLDER);
        fs::create_dir_all(&folder).expect("the staff's folder");
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(folder.join(CURRENT));
        writeln!(log.expect("the log"), "{}", began.line().expect("a line"))
            .expect("a line in the log");
    }

    fn write(&self, text: &str) {
        let file = self.reviews.projects.join("shop");
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(file.join(format!("{CONVERSATION}.jsonl")));
        file.expect("the transcript")
            .write_all(text.as_bytes())
            .expect("it grows");
    }

    /// The reader's block, written at `second`.
    fn did(&self, second: u32, block: &str) {
        let at = at(second).to_string().replace("+00:00", ".000Z");
        self.write(&format!(
            "{{\"type\":\"assistant\",\"timestamp\":\"{at}\",\"message\":{{\"model\":\"claude-opus-5-6\",\"content\":[{block}]}}}}\n"
        ));
    }

    fn says(&self, second: u32, text: &str) {
        self.did(second, &format!(r#"{{"type":"text","text":"{text}"}}"#));
    }

    /// An ask to the reader.
    fn asked(&self, second: u32, by: &str, text: &str) {
        self.sends(second, by, text, |_| {});
    }

    /// A message to the reader, as `changed`.
    fn sends(
        &self,
        second: u32,
        by: &str,
        text: &str,
        changed: impl Fn(&mut Sent),
    ) -> MessageId {
        let mut sent = Sent {
            id: self.reviews.room.read(Mailroom::next_id),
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
        let added = self.reviews.room.add(vec![Record::Sent(sent)]);
        added.expect("a message");
        id
    }

    fn seats(&mut self, looks: Vec<Option<Vec<TakenSeat>>>) {
        self.reviews.seats = Arc::new(Looks(Mutex::new(looks)));
    }

    fn answer(&self) -> Review {
        self.reviews.serve(ask()).expect("an answer")
    }

    /// One in which dev-1 took the row `row` of T-0004, which is hidden.
    fn with_row(row: &str) -> Desk {
        let desk = Desk::open();
        desk.page.log("T-0004", 2, "local_dev", taken(row));
        desk
    }

    /// The answer about dev-1, who has the seat in place of rev-1, while the plan of T-0004 has these `rows`.
    fn answer_of_dev(mut self, rows: &str) -> Review {
        let folder = self.page.home.path().join("tasks/T-0004");
        let plan = format!("| subtask | owner | state |\n|---|---|---|\n{rows}");
        fs::write(folder.join("plan.md"), plan).expect("a plan");
        self.runs("local_dev");
        let own = TakenSeat {
            to: "local_dev".into(),
            name: Some("dev-1".into()),
            ..seat()
        };
        self.seats(vec![Some(vec![own])]);
        let ask = Ask {
            reader: "dev-1".parse().expect("a name"),
            ..ask()
        };
        self.reviews.serve(ask).expect("an answer")
    }

    fn chat(&self) -> Chat {
        match self.answer() {
            Review::Chat(chat) => chat,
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

    fn shown(&self, text: &str) -> Shown {
        let screen = self.reviews.screens.screen().expect("the judge");
        let passage = Passage::of(text, &[], &screen, &[]);
        Shown::Text(passage.expect("a passage"))
    }

    fn said(&self, text: &str) -> Doing {
        Doing::Said {
            text: self.shown(text),
        }
    }
}

fn ask() -> Ask {
    Ask {
        change: OPEN.parse().expect("a link"),
        reader: "rev-1".parse().expect("a name"),
    }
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
    for n in 1..ReviewRoute::MOST {
        desk.says(TAKEN + 3, &format!("Line {n}."));
    }
    let chat = desk.chat();
    assert!(chat.more);
    assert_eq!(chat.lines.len(), ReviewRoute::MOST);
    assert_eq!(chat.lines[0].what, Doing::Said { text: Shown::Held });
    assert_eq!(chat.lines[1].what, desk.said("Line 1."));
}

/// Break: tell of the newest lines alone that there are earlier ones.
#[test]
fn a_session_that_began_anew_under_the_seat_has_earlier_lines() {
    let desk = Desk::open();
    desk.says(TAKEN + 3, "I read it again.");
    assert!(!desk.chat().more);
    desk.begins(REV, TAKEN + 2);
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
        assert_eq!(desk.answer(), Review::Over);
    }
    desk.seats(vec![None]);
    desk.reviews.serve(ask()).expect_err("no seat is known yet");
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
    assert_eq!(chat.since, at(TAKEN + 5));
    let said: Vec<_> = chat
        .lines
        .into_iter()
        .skip(1)
        .map(|line| line.what)
        .collect();
    assert_eq!(said, [desk.said("It holds.")]);

    desk.seats(vec![Some(vec![seat()]), Some(vec![later])]);
    let refused = desk.reviews.serve(ask()).expect_err("the time moved");
    assert!(refused.to_string().contains("ask again"), "{refused}");
}

/// Break: look at the seats only before the session is read.
#[test]
fn a_seat_or_hidden_work_that_changes_during_the_read_counts() {
    let mut desk = Desk::open();
    desk.says(TAKEN + 1, "I read it.");
    desk.seats(vec![Some(vec![seat()]), Some(Vec::new())]);
    assert_eq!(desk.answer(), Review::Over);

    let hidden = TakenSeat {
        change: HIDDEN.parse().expect("a link"),
        task: "T-0008".into(),
        ..seat()
    };
    desk.seats(vec![Some(vec![seat()]), Some(vec![seat(), hidden])]);
    assert_eq!(desk.answer(), Review::NotShown);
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
            matches!(answer, Review::Chat(_)),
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
        assert_eq!(matches!(desk.answer(), Review::Chat(_)), shown, "{second}");
    }
    for (judged, shown) in [(HIDDEN, true), (OPEN, false)] {
        let desk = Desk::open();
        desk.asked(TAKEN - 60, WATCHER, &call);
        desk.page
            .log("T-0008", TAKEN - 1, REV, verdict(judged).into());
        assert_eq!(matches!(desk.answer(), Review::Chat(_)), shown, "{judged}");
    }
}

/// Breaks: forget a hidden row once it is done or given back; count one that ended before the seat.
#[test]
fn a_hidden_row_that_ends_with_the_seat_hides_the_chat() {
    let answer = |end: Option<u32>| {
        let desk = Desk::with_row("Prices");
        if let Some(second) = end {
            let ended = Finished {
                row: "Prices".into(),
                results: Vec::new(),
                dropped: None,
                seen: None,
                parts: Vec::new(),
                met: Vec::new(),
                beside: None,
            };
            // What the reader writes itself hides the chat already.
            desk.page
                .log("T-0004", second, "local_manager", ended.into());
        }
        desk.answer_of_dev("| Prices of all | dev-1 | done |\n")
    };
    assert_eq!(answer(None), Review::NotShown, "nothing tells its end");
    assert_eq!(answer(Some(TAKEN + 1)), Review::NotShown);
    assert!(matches!(answer(Some(TAKEN - 1)), Review::Chat(_)));
}

/// Breaks: take a merge for the end of a row that the plan has open; or count one that the plan has closed.
#[test]
fn a_hidden_row_whose_request_merged_counts_while_it_is_open() {
    let url = "https://github.com/acme/shop/pull/12";
    for (state, shown) in [("in work", false), ("done", true)] {
        let desk = Desk::with_row("Prices");
        let line = |second: u32, kind: &str, by: &str, rest: &str| {
            let at = at(second);
            let line = format!(
                r#"{{"v":1,"at":"{at}","kind":"{kind}","session":"{by}","url":"{url}",{rest}}}"#
            );
            desk.page.line("T-0004", &line);
        };
        line(3, "pr", "local_dev", r#""author":"""#);
        line(4, "pr-row", "local_dev", r#""row":"Prices","beside":[]"#);
        line(
            TAKEN - 60,
            "settled",
            "local_manager",
            r#""state":"MERGED""#,
        );
        let answer =
            desk.answer_of_dev(&format!("| Prices of all | dev-1 | {state} |\n"));
        assert_eq!(matches!(answer, Review::Chat(_)), shown, "{state}");
    }
}

/// Break: judge the first line shown by the line before it alone, which may have no text.
#[test]
fn a_split_name_whose_first_half_left_the_window_is_held() {
    let desk = Desk::open();
    desk.says(TAKEN + 1, "It is in T-0004.");
    desk.did(TAKEN + 2, r#"{"type":"tool_use","name":"Grep","input":{}}"#);
    desk.says(TAKEN + 3, "Prices");
    for n in 1..ReviewRoute::MOST {
        desk.says(TAKEN + 4, &format!("Line {n}."));
    }
    assert_eq!(desk.chat().lines[0].what, Doing::Said { text: Shown::Held });
}

/// Breaks: leave out what the reader wrote in a hidden task, or a hidden row it has; count a colleague's.
#[test]
fn hidden_work_in_the_tasks_hides_the_chat() {
    let wrote = |second, session: &str| {
        let desk = Desk::open();
        let body = verdict(HIDDEN).into();
        desk.page.log("T-0008", second, session, body);
        desk.answer()
    };
    assert_eq!(wrote(TAKEN + 1, REV), Review::NotShown);
    assert!(matches!(wrote(TAKEN + 1, "local_dev"), Review::Chat(_)));
    assert!(matches!(wrote(TAKEN - 1, REV), Review::Chat(_)));

    let has = |row: &str| {
        Desk::with_row(row)
            .answer_of_dev("| Prices of all | dev-1 | open |\n| Door | dev-1 | open |\n")
    };
    assert_eq!(has("Prices"), Review::NotShown);
    assert!(matches!(has("Door"), Review::Chat(_)));
}

/// Break: take a session that cannot be read for one in which nothing was done.
#[test]
fn a_session_without_a_transcript_is_not_shown() {
    let desk = Desk::open();
    assert!(matches!(desk.answer(), Review::Chat(_)));
    let transcript = format!("shop/{CONVERSATION}.jsonl");
    fs::remove_file(desk.reviews.projects.join(transcript)).expect("it goes");
    assert_eq!(desk.answer(), Review::NotShown);
}

/// Break: look for a session called as the role.
#[test]
fn a_seat_asked_of_the_manager_is_its_holder_s() {
    let mut desk = Desk::open();
    desk.runs("local_manager");
    desk.says(TAKEN + 1, "I read it.");
    let asked = TakenSeat {
        to: MANAGER.into(),
        ..seat()
    };
    desk.seats(vec![Some(vec![asked])]);
    assert_eq!(desk.told()[1..], [desk.said("I read it.")]);
}
