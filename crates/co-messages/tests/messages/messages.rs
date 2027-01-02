//! The messages log's lines, as the Python co's `json.dumps` writes them, read as records and come out byte-equal;
//! and what a message says of itself: when it wakes, whom it asks, how it shows, what it repeats.

use std::{
    collections::HashSet,
    mem,
    time::Duration,
};

use co_core::At;
use co_messages::messages::{
    Prompt,
    WATCHER,
    record::{
        Called,
        Decided,
        Matter,
        MessageId,
        Read,
        Record,
        Sent,
        Teller,
        Wake,
    },
};

pub(crate) fn id(text: &str) -> MessageId {
    text.parse().unwrap()
}

/// A moment `s` seconds after 10:00 on the day the tests run in.
fn at(s: u32) -> At {
    format!(
        "2026-12-17T{:02}:{:02}:{:02}+00:00",
        10 + s / 3600,
        s / 60 % 60,
        s % 60
    )
    .parse()
    .unwrap()
}

/// The id `M-0007` of 7: one the history gave.
pub(crate) fn numbered(n: u32) -> MessageId {
    id(&format!("M-{n:04}"))
}

/// Message `n`, sent `s` seconds after 10:00 from `sender` to `to`, the first recipient its address.
pub(crate) fn sent(n: u32, s: u32, sender: &str, to: &[&str]) -> Sent {
    Sent {
        id: numbered(n),
        at: at(s),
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

/// A line of each kind, with each field a kind may leave out once there and once not.
const EACH_KIND: &str = include_str!("../data/each-kind.jsonl");

/// Break: a kind's name or a field's place differing between what is read and what is written.
#[test]
fn a_line_of_each_kind_comes_out_byte_equal() {
    let mut kinds = HashSet::new();
    for line in EACH_KIND.lines() {
        let record: Record =
            serde_json::from_str(line).unwrap_or_else(|e| panic!("{line}: {e}"));
        assert_eq!(record.line().unwrap(), line);
        kinds.insert(mem::discriminant(&record));
    }
    assert_eq!(kinds.len(), 23, "a line of each kind");
}

/// Break: refuse a merge line that says of itself whether its request is a joint one, and the log does not read.
#[test]
fn a_merge_line_that_says_joint_reads_as_one_that_does_not() {
    let line = |joint: &str| -> Record {
        let line = format!(
            r#"{{"v": 1, "kind": "merge_line", "id": "M-200000", "by": "local_a", "pr": "https://github.com/o/r/pull/7", "sha": "9a8b7c"{joint}}}"#
        );
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("{line}: {e}"))
    };
    assert_eq!(line(r#", "joint": true"#), line(""));
}

#[test]
fn a_sent_line_keeps_python_spacing_and_its_characters_past_ascii() {
    let line = "{\"v\": 1, \"kind\": \"sent\", \"id\": \"M-0007\", \"at\": \"2026-12-17T10:35:20+00:00\", \"sender\": \
                \"local_peer\", \"name\": \"dev-8\", \"to\": [\"local_a\", \"local_b\"], \"address\": \"developer\", \
                \"text\": \"Café ☕ \\\"quoted\\\"\\n\\ttab \\u001b esc \u{7f} del 😀\", \"notice\": true, \"wake\": \
                \"ride\"}";
    let record: Record = serde_json::from_str(line).unwrap();
    assert_eq!(
        record,
        Record::Sent(Sent {
            id: id("M-0007"),
            at: "2026-12-17T10:35:20+00:00".parse().unwrap(),
            sender: "local_peer".into(),
            name: "dev-8".into(),
            to: vec!["local_a".into(), "local_b".into()],
            address: "developer".into(),
            text: "Café ☕ \"quoted\"\n\ttab \u{1b} esc \u{7f} del 😀".into(),
            meeting: None,
            notice: true,
            no_deadline: false,
            answer: false,
            reply: None,
            asks_back: false,
            acts: Vec::new(),
            files: Vec::new(),
            moved_from: None,
            follows: None,
            offer: false,
            wake: Some(Wake::Ride),
            about: None,
            from: None,
            teller: None,
        })
    );
    assert_eq!(record.line().unwrap(), line);
}

#[test]
fn a_read_mark_escapes_every_character_past_ascii_as_python_s_default_does() {
    let line = r#"{"v": 1, "kind": "read", "id": "M-0007", "reader": "l\u00f3cal_\u00fc\ud83d\ude00\u007f", "at": "2026-12-17T10:36:00+00:00"}"#;
    let record: Record = serde_json::from_str(line).unwrap();
    assert_eq!(
        record,
        Record::Read(Read {
            id: id("M-0007"),
            reader: "lócal_ü😀\u{7f}".into(),
            at: "2026-12-17T10:36:00+00:00".parse().unwrap(),
        })
    );
    assert_eq!(record.line().unwrap(), line);
}

#[test]
fn a_meeting_and_its_decision_come_out_as_written() {
    let called = r#"{"v": 1, "kind": "meeting", "id": "G-0001", "at": "2026-12-17T10:00:00+00:00", "topic": "Wö", "caller": "local_a", "attendees": ["local_a", "local_b"]}"#;
    let decided = r#"{"v": 1, "kind": "decided", "id": "G-0001", "at": "2026-12-17T11:00:00+00:00", "by": "local_a", "decision": "Ship it.", "owner": "local_b"}"#;
    let (called_record, decided_record): (Record, Record) = (
        serde_json::from_str(called).unwrap(),
        serde_json::from_str(decided).unwrap(),
    );
    assert_eq!(
        called_record,
        Record::Meeting(Called {
            id: "G-0001".parse().unwrap(),
            at: "2026-12-17T10:00:00+00:00".parse().unwrap(),
            topic: "Wö".into(),
            caller: "local_a".into(),
            attendees: vec!["local_a".into(), "local_b".into()],
            task: None,
        })
    );
    assert_eq!(
        decided_record,
        Record::Decided(Decided {
            id: "G-0001".parse().unwrap(),
            at: "2026-12-17T11:00:00+00:00".parse().unwrap(),
            by: "local_a".into(),
            decision: "Ship it.".into(),
            owner: "local_b".into(),
        })
    );
    assert_eq!(
        (
            called_record.line().unwrap(),
            decided_record.line().unwrap()
        ),
        (called.into(), decided.into())
    );
}

#[test]
fn a_line_logged_before_v2_reads_with_no_wake_and_writes_none() {
    let line = r#"{"v": 1, "kind": "sent", "id": "M-0001", "at": "2026-11-01T09:00:00+00:00", "sender": "local_a", "name": "dev-1", "to": ["local_b"], "address": "dev-2", "text": "Which base?"}"#;
    let record: Record = serde_json::from_str(line).unwrap();
    assert!(matches!(
        &record,
        Record::Sent(Sent {
            wake: None,
            notice: false,
            ..
        })
    ));
    assert_eq!(record.line().unwrap(), line);
}

/// Breaks: refuse the line for a thing of a kind that a later co knows; or lose the duty with it.
#[test]
fn a_message_names_its_duty_and_what_it_is_of() {
    let line = |teller: &str| {
        format!(
            r#"{{"v": 1, "kind": "sent", "id": "M-0001", "at": "2026-11-01T09:00:00+00:00", "sender": "co-watch", "name": "co-watch", "to": ["local_b"], "address": "dev-2", "text": "News.", "teller": {teller}}}"#
        )
    };
    let read = |line: &str| {
        let Record::Sent(sent) = serde_json::from_str(line).unwrap() else {
            panic!("a sent line")
        };
        sent.teller
    };
    let teller = |of| {
        Some(Teller {
            duty: "last-merge".to_owned(),
            of,
        })
    };
    for (of, text) in [
        (
            Matter::Row("T-0001/Menu".parse().unwrap()),
            r#"{"row": "T-0001/Menu"}"#,
        ),
        (
            Matter::Message("M-0007".parse().unwrap()),
            r#"{"message": "M-0007"}"#,
        ),
    ] {
        let line = line(&format!(r#"{{"duty": "last-merge", "of": {text}}}"#));
        assert_eq!(read(&line), teller(Some(of)));
        let record: Record = serde_json::from_str(&line).unwrap();
        assert_eq!(record.line().unwrap(), line);
    }
    let later = line(r#"{"duty": "last-merge", "of": {"release": "v1"}}"#);
    assert_eq!(read(&later), teller(None));
    assert_eq!(read(&line("7")), None);
}

#[test]
fn a_line_before_v2_wakes_as_it_did_then_and_a_later_value_wakes_now() {
    let notice = |sender: &str| Sent {
        notice: true,
        ..sent(1, 0, sender, &["local_b"])
    };
    assert_eq!(sent(1, 0, "local_a", &["local_b"]).wakes(), Wake::Now);
    assert_eq!(notice("local_a").wakes(), Wake::Ride);
    assert_eq!(notice(WATCHER).wakes(), Wake::Now);
    assert_eq!(
        Sent {
            answer: true,
            ..notice("local_a")
        }
        .wakes(),
        Wake::Now
    );
    assert_eq!(
        Sent {
            wake: Some(Wake::Ride),
            ..sent(1, 0, "local_a", &["local_b"])
        }
        .wakes(),
        Wake::Ride
    );
    let later = r#"{"v": 1, "kind": "sent", "id": "M-0001", "at": "2026-11-01T09:00:00+00:00", "sender": "local_a", "name": "dev-1", "to": ["local_b"], "address": "dev-2", "text": "Which base?", "notice": true, "wake": "soon"}"#;
    let Record::Sent(later) = serde_json::from_str(later).unwrap() else {
        panic!("a sent line")
    };
    assert_eq!(later.wakes(), Wake::Now);
}

#[test]
fn an_answer_prompts_and_summons_no_turn_and_a_notice_asks_no_answer() {
    let answer = Sent {
        notice: true,
        answer: true,
        ..sent(1, 0, "local_a", &["local_b"])
    };
    assert!(answer.prompts() && !answer.summons());
    assert!(sent(1, 0, "local_a", &["local_b"]).asks_answer());
    assert!(
        !Sent {
            notice: true,
            ..sent(1, 0, "local_a", &["local_b"])
        }
        .asks_answer()
    );
    assert!(!sent(1, 0, WATCHER, &["local_b"]).asks_answer());
    assert!(
        Sent {
            asks_back: true,
            ..sent(1, 0, WATCHER, &["local_b"])
        }
        .asks("local_b")
    );
    assert!(
        !Sent {
            meeting: Some("G-0001".parse().unwrap()),
            ..sent(1, 0, "local_a", &["local_b"])
        }
        .asks_answer()
    );
}

#[test]
fn the_same_text_resent_unanswered_within_its_window_is_the_earlier_message() {
    let first = Sent {
        address: "developer".into(),
        ..sent(1, 0, "local_a", &["local_b"])
    };
    let again = |s: u32| Sent {
        id: id("M-0009"),
        at: at(s),
        ..first.clone()
    };
    let elsewhere = Sent {
        id: id("M-0002"),
        at: at(10),
        address: "reviewer".into(),
        ..first.clone()
    };
    let logged = [first.clone(), elsewhere];
    assert_eq!(again(120).repeats(&logged).map(|m| m.id), Some(first.id));
    assert_eq!(again(121).repeats(&logged), None, "past the window");
    for other in [
        Sent {
            notice: true,
            ..again(60)
        },
        Sent {
            no_deadline: true,
            ..again(60)
        },
        Sent {
            answer: true,
            ..again(60)
        },
        // The same words answering another ask resolve that one, so they are no repeat.
        Sent {
            reply: Some(id("M-0005")),
            ..again(60)
        },
        Sent {
            offer: true,
            ..again(60)
        },
    ] {
        assert_eq!(other.repeats(&logged), None, "other flags: {other:?}");
    }
    assert_eq!(
        Sent {
            text: "Which head?".into(),
            ..again(60)
        }
        .repeats(&logged),
        None,
        "another text"
    );
    let answered = [first.clone(), sent(2, 30, "local_b", &["local_a"])];
    assert_eq!(
        again(60).repeats(&answered),
        None,
        "a recipient wrote back since"
    );
    let row = |sent: Sent| Sent {
        to: vec!["developer/work/T-0001/Menu".into()],
        ..sent
    };
    let by_its_worker = Sent {
        answer: true,
        reply: Some(first.id),
        ..sent(2, 30, "local_b", &["local_a"])
    };
    let waits = [row(first.clone())];
    assert_eq!(again(60).repeats(&waits).map(|m| m.id), Some(first.id));
    let answered = [row(first.clone()), by_its_worker];
    assert_eq!(
        again(60).repeats(&answered),
        None,
        "whoever works there answered"
    );
}

#[test]
fn a_quiet_window_still_running_is_a_prompt_of_its_whole_seconds_left() {
    assert_eq!(
        Prompt::after(Duration::from_millis(41_200)).line().unwrap(),
        r#"{"ids": [], "wait_s": 42, "reminder": ""}"#
    );
    let named = Prompt {
        reminder: "from Grün".into(),
        ..Prompt::default()
    };
    assert_eq!(
        named.line().unwrap(),
        r#"{"ids": [], "wait_s": 0, "reminder": "from Gr\u00fcn"}"#,
        "escaped as json.dumps does"
    );
    assert_eq!(
        Prompt {
            compact: Some("Keep the plan.".into()),
            ..Prompt::default()
        }
        .line()
        .unwrap(),
        r#"{"ids": [], "wait_s": 0, "reminder": "", "compact": "Keep the plan."}"#
    );
}
