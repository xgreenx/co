//! Asks at an action nobody works on: when its lead hears of one, and what becomes of it once the action is over.

use std::{
    iter,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Presence,
    Refusal,
    StaffRow,
};
use co_messages::{
    members::{
        Reach,
        Staff,
        Standing,
        Told,
    },
    messages::{
        mailroom::{
            Mailroom,
            Runners,
        },
        record::{
            MessageId,
            Record,
            Sent,
            Wake,
        },
    },
    msg::decisions::LogEnd,
};
use co_store::{
    action::Action,
    settings::SettingsSet,
};
use co_watch::{
    duty::{
        Passed,
        news::Bell,
    },
    pieceasks::{
        PieceAsks,
        PieceAsksTold,
    },
};

use crate::{
    calls::Rows,
    duties::Desk,
};

const ROW: &str = "developer/work/T-0001/Menu";

/// The staff of a desk, whose every action stands as a test says.
struct Stands {
    staff: Arc<dyn Staff>,
    standing: Mutex<Standing>,
    lead: Option<&'static str>,
}

impl Staff for Stands {
    fn reach(&self) -> Result<Reach, Refusal> {
        self.staff.reach()
    }

    fn told(&self, _: &Action, _: &SettingsSet) -> Result<Told, Refusal> {
        Ok(Told {
            standing: *self.standing.lock().expect("a standing"),
            lead: self.lead.map(str::to_owned),
            instead: None,
        })
    }
}

/// Break: tell of it before it is known who works on what, at once, or at each pass; or leave it open where nobody will ever go on.
#[test]
fn a_lead_hears_once_of_an_ask_that_waits_long_and_its_sender_of_the_end() {
    let desk = Desk::new();
    desk.at("2026-12-17T10:00:00Z");
    let ask = desk.room.read(Mailroom::next_id);
    let line = format!(
        r#"{{"id":"{ask}","at":"2026-12-17T10:00:00+00:00","sender":"local_developer","name":"dry-developer","to":["{ROW}"],"address":"{ROW}","text":"Which base?","asks_back":true}}"#
    );
    let sent: Sent = serde_json::from_str(&line).expect("an ask");
    desk.room.add(vec![Record::Sent(sent)]).expect("a send");

    let staff = Arc::new(Stands {
        staff: desk.staff.clone(),
        standing: Mutex::new(Standing::Open),
        lead: Some("local_team-lead"),
    });
    let mut duty = PieceAsks {
        sends: desk.duties.sends.clone(),
        staff: staff.clone(),
        tasks: desk.staff.clone(),
        attendance: Rows::default(),
        offers: Bell::hung().0,
        next: None,
    };
    let mut turn = |at: &str| -> Vec<(String, String)> {
        desk.at(at);
        let Passed::Told(ids) = desk.duties.turn(&mut duty) else {
            panic!("the turn did not run")
        };
        let logged = ids.into_iter().map(|id| desk.room.logged(id));
        logged.map(|sent| (sent.to.concat(), sent.text)).collect()
    };
    assert_eq!(
        turn("2026-12-17T10:45:00Z"),
        [],
        "who works on it is not known yet"
    );
    let staff_log = LogEnd {
        file: PathBuf::from("staff/events.jsonl"),
        end: 0,
    };
    desk.room.run(Runners::default(), Some(staff_log));
    assert_eq!(turn("2026-12-17T10:29:00Z"), []);
    let [(to, text)] = <[_; 1]>::try_from(turn("2026-12-17T10:31:00Z")).expect("one");
    assert_eq!(to, "local_team-lead");
    assert!(
        text.contains(ROW)
            && text.contains(&ask.to_string())
            && text.contains("> Which base?"),
        "{text}"
    );
    assert_eq!(turn("2026-12-17T10:40:00Z"), [], "once");

    *staff.standing.lock().expect("a standing") = Standing::Over;
    turn("2026-12-17T10:50:00Z");
    desk.room.read(|mailroom| {
        assert_eq!(mailroom.unrun().len(), 0);
        let mail = mailroom.inbox("local_developer");
        let told = mail.unread().last().map(|sent| sent.text.clone());
        assert!(told.is_some_and(|told| told.contains("is over")));
    });
}

/// Break: ring before the end of what is over, and a free chat gives up its place for a question that nobody waits for.
#[test]
fn a_free_chat_is_looked_for_only_while_the_question_is_not_over() {
    for (standing, rings) in [(Standing::Open, true), (Standing::Over, false)] {
        let desk = Desk::new();
        desk.at("2026-12-17T10:00:00Z");
        let ask = desk.room.read(Mailroom::next_id);
        let at = "architect/research/T-0001/Menu";
        let line = format!(
            r#"{{"id":"{ask}","at":"2026-12-17T10:00:00+00:00","sender":"local_developer","name":"dry-developer","to":["{at}"],"address":"{at}","text":"Which base?","asks_back":true}}"#
        );
        let sent: Sent = serde_json::from_str(&line).expect("an ask");
        desk.room.add(vec![Record::Sent(sent)]).expect("a send");
        let staff_log = LogEnd {
            file: PathBuf::from("staff/events.jsonl"),
            end: 0,
        };
        desk.room.run(Runners::default(), Some(staff_log));
        let (offers, news) = Bell::hung();
        let mut duty = PieceAsks {
            sends: desk.duties.sends.clone(),
            staff: Arc::new(Stands {
                staff: desk.staff.clone(),
                standing: Mutex::new(standing),
                lead: None,
            }),
            tasks: desk.staff.clone(),
            attendance: Rows::default(),
            offers,
            next: None,
        };
        desk.duties.turn(&mut duty);
        // Without the bell a wait ends at once, by a ring that came or by none.
        drop(duty);
        let mut news = news.taken().expect("the news");
        assert_eq!(news.wait().is_ok(), rings, "{standing:?}");
    }
}

/// Break: quote the words to the role, and each lead of the company reads what stays with the members of one task.
#[test]
fn without_a_lead_of_its_task_an_ask_that_waits_is_told_without_its_words() {
    let desk = Desk::new();
    desk.at("2026-12-17T10:00:00Z");
    let ask = desk.room.read(Mailroom::next_id);
    let line = format!(
        r#"{{"id":"{ask}","at":"2026-12-17T10:00:00+00:00","sender":"local_developer","name":"dry-developer","to":["{ROW}"],"address":"{ROW}","text":"Which base?","asks_back":true}}"#
    );
    let sent: Sent = serde_json::from_str(&line).expect("an ask");
    desk.room.add(vec![Record::Sent(sent)]).expect("a send");
    let staff_log = LogEnd {
        file: PathBuf::from("staff/events.jsonl"),
        end: 0,
    };
    desk.room.run(Runners::default(), Some(staff_log));
    let mut duty = PieceAsks {
        sends: desk.duties.sends.clone(),
        staff: Arc::new(Stands {
            staff: desk.staff.clone(),
            standing: Mutex::new(Standing::Open),
            lead: None,
        }),
        tasks: desk.staff.clone(),
        attendance: Rows::default(),
        offers: Bell::hung().0,
        next: None,
    };
    desk.at("2026-12-17T10:31:00Z");
    let Passed::Told(told) = desk.duties.turn(&mut duty) else {
        panic!("the turn did not run")
    };
    let [told] = told[..] else {
        panic!("one word: {told:?}")
    };
    let told = desk.room.logged(told);
    assert_eq!(told.to, ["local_team-lead"]);
    assert!(
        told.text.contains(&ask.to_string()) && !told.text.contains("Which base?"),
        "{}",
        told.text
    );
}

/// Breaks: tell nobody of an answer that lies where nobody works; or name it alone to a lead, whom it does not open to.
#[test]
fn a_lead_reads_an_answer_that_waits_long_where_nobody_works() {
    let desk = Desk::new();
    desk.at("2026-12-17T10:00:00Z");
    let ids: Vec<MessageId> = desk.room.read(|mailroom| {
        iter::successors(Some(mailroom.next_id()), |id| Some(id.next()))
            .take(2)
            .collect()
    });
    let [ask, answer] = ids[..] else {
        panic!("two ids")
    };
    for line in [
        format!(
            r#"{{"id":"{ask}","at":"2026-12-17T10:00:00+00:00","sender":"local_developer","name":"dry-developer","to":["local_peer"],"address":"dry-peer","text":"Which base has T-0001/Menu?","asks_back":true,"from":"{ROW}"}}"#
        ),
        format!(
            r#"{{"id":"{answer}","at":"2026-12-17T10:00:00+00:00","sender":"local_peer","name":"dry-peer","to":["{ROW}"],"address":"{ROW}","text":"Main.","answer":true,"reply":"{ask}"}}"#
        ),
    ] {
        let sent: Sent = serde_json::from_str(&line).expect("a message");
        desk.room.add(vec![Record::Sent(sent)]).expect("a send");
    }
    let staff_log = LogEnd {
        file: PathBuf::from("staff/events.jsonl"),
        end: 0,
    };
    desk.room.run(Runners::default(), Some(staff_log));
    let mut duty = PieceAsks {
        sends: desk.duties.sends.clone(),
        staff: Arc::new(Stands {
            staff: desk.staff.clone(),
            standing: Mutex::new(Standing::Open),
            lead: Some("local_team-lead"),
        }),
        tasks: desk.staff.clone(),
        attendance: Rows::default(),
        offers: Bell::hung().0,
        next: None,
    };
    desk.at("2026-12-17T10:31:00Z");
    let Passed::Told(told) = desk.duties.turn(&mut duty) else {
        panic!("the turn did not run")
    };
    let [told] = told[..] else {
        panic!("one word: {told:?}")
    };
    let told = desk.room.logged(told);
    assert_eq!(told.to, ["local_team-lead"]);
    assert!(
        told.text.contains(&answer.to_string()) && told.text.contains("> Main."),
        "{}",
        told.text
    );
}

/// Breaks: ring the member while it works on something else; leave it to a lead, whom the watcher's own word asks nothing;
/// or say it at each pass.
#[test]
fn who_has_a_row_and_rests_hears_once_that_something_waits_there() {
    let desk = Desk::new();
    desk.at("2026-12-17T10:00:00Z");
    let action: Action = ROW.parse().expect("an action");
    let mut runners = Runners::default();
    runners.has(action, "local_developer");
    let staff_log = LogEnd {
        file: PathBuf::from("staff/events.jsonl"),
        end: 0,
    };
    desk.room.run(runners, Some(staff_log));
    let sends = desk.duties.sends.clone();
    let text = "T-0001/Menu has a red check.";
    let told = sends.send("local_developer", text, true, Wake::Now);
    let told = desk.room.logged(told.expect("a word"));
    assert_eq!(told.to, [ROW], "it lies at the row");

    let rows = Rows::default();
    let is = |state: Presence| {
        *rows.0.lock().expect("the rows") = vec![StaffRow {
            session: "local_developer".to_owned(),
            name: "dry-developer".to_owned(),
            role: "developer".to_owned(),
            hired: "2026-12-17".to_owned(),
            state,
            since: None,
            unread: 0,
            woke: None,
            limits: Vec::new(),
            older_settings: false,
        }];
    };
    let mut duty = PieceAsks {
        sends,
        staff: Arc::new(Stands {
            staff: desk.staff.clone(),
            standing: Mutex::new(Standing::Open),
            lead: Some("local_team-lead"),
        }),
        tasks: desk.staff.clone(),
        attendance: rows.clone(),
        offers: Bell::hung().0,
        next: None,
    };
    let mut turn = |at: &str| -> Vec<(String, String)> {
        desk.at(at);
        let Passed::Told(ids) = desk.duties.turn(&mut duty) else {
            panic!("the turn did not run")
        };
        let logged = ids.into_iter().map(|id| desk.room.logged(id));
        logged.map(|sent| (sent.to.concat(), sent.text)).collect()
    };
    is(Presence::Working);
    assert_eq!(turn("2026-12-17T10:45:00Z"), []);
    is(Presence::Idle);
    let [(to, text)] = <[_; 1]>::try_from(turn("2026-12-17T10:46:00Z")).expect("one");
    assert_eq!(to, "local_developer");
    assert!(text.contains("`co take T-0001 Menu`"), "{text}");
    assert_eq!(turn("2026-12-17T10:47:00Z"), [], "once");
}

/// Break: drop what an earlier version kept, and a lead hears of each ask again; read the new record as the old one; or write
/// one without `moved`, which the version before does not read after a step back.
#[test]
fn the_record_of_an_earlier_version_reads_and_so_does_its_own() {
    let old: PieceAsksTold = serde_json::from_str(r#"["M-200001"]"#).expect("a record");
    let moved = r#"{"told":["M-200001"],"rung":[],"moved":true}"#;
    let moved: PieceAsksTold = serde_json::from_str(moved).expect("a record");
    assert_eq!(moved, old);
    let bare = r#"{"told":["M-200001"],"rung":[]}"#;
    let bare: PieceAsksTold = serde_json::from_str(bare).expect("a record");
    assert_eq!(bare, old);
    let text = serde_json::to_string(&old).expect("a text");
    assert_eq!(text, r#"{"told":["M-200001"],"rung":[],"moved":true}"#);
    let again: PieceAsksTold = serde_json::from_str(&text).expect("its own");
    assert_eq!(again, old);
}
