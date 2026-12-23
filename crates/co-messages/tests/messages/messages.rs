//! The messages log's lines, as the Python co's `json.dumps` writes them, read as records and come out byte-equal;
//! and what a message says of itself: when it wakes, whom it asks, how it shows, what it repeats.

use co_core::At;
use co_messages::messages::record::{Called, Decided, MessageId, Read, Record, Sent, Until, Wake};
use co_messages::messages::{Prompt, WATCHER};
use std::collections::HashSet;
use std::mem;
use std::time::Duration;

fn id(text: &str) -> MessageId {
    text.parse().unwrap()
}

/// A moment `s` seconds after 10:00 on the day the tests run in.
fn at(s: u32) -> At {
    format!("2026-12-17T{:02}:{:02}:{:02}+00:00", 10 + s / 3600, s / 60 % 60, s % 60)
        .parse()
        .unwrap()
}

/// Names: a park's moment is any full RFC 3339 time, kept in co's own form of it. Breaks: read co's form alone, and a
/// time that ends in Z is refused; read a time without its zone, and nobody can say which moment it is.
#[test]
fn a_park_s_moment_is_any_full_time() {
    let read = |text: &str| text.parse::<Until>().map(|until| until.to_string()).ok();
    for text in [
        "2026-12-22T09:15:00Z",
        "2026-12-22 09:15:00Z",
        "2026-12-22T09:15:00+00:00",
    ] {
        assert_eq!(read(text).as_deref(), Some("2026-12-22T09:15:00+00:00"), "{text}");
    }
    let east = "2026-12-22T09:15:00+03:00";
    assert_eq!(read(east).as_deref(), Some(east));
    for text in ["2026-12-22T09:15:00", "2026-12-22", "tomorrow", "09:15Z"] {
        assert_eq!(read(text), None, "{text}");
    }
}

/// Message `n`, sent `s` seconds after 10:00 from `sender` to `to`, the first recipient its address.
fn sent(n: u32, s: u32, sender: &str, to: &[&str]) -> Sent {
    Sent {
        id: id(&format!("M-{n:04}")),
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
        moved_from: None,
        follows: None,
        offer: false,
        wake: None,
    }
}

/// A line of each kind, with each field a kind may leave out once there and once not.
const EACH_KIND: &str = include_str!("../data/each-kind.jsonl");

/// Break: a kind's name or a field's place differing between what is read and what is written.
#[test]
fn a_line_of_each_kind_comes_out_byte_equal() {
    let mut kinds = HashSet::new();
    for line in EACH_KIND.lines() {
        let record: Record = serde_json::from_str(line).unwrap_or_else(|e| panic!("{line}: {e}"));
        assert_eq!(record.line().unwrap(), line);
        kinds.insert(mem::discriminant(&record));
    }
    assert_eq!(kinds.len(), 17, "a line of each kind");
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
            moved_from: None,
            follows: None,
            offer: false,
            wake: Some(Wake::Ride),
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
        (called_record.line().unwrap(), decided_record.line().unwrap()),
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
    assert_eq!(again(60).repeats(&answered), None, "a recipient wrote back since");
}

/// The three messages T16's Python printed the expected text of: a notice, the watcher's offer, a meeting's message.
fn shown() -> [Sent; 3] {
    let notice = Sent {
        id: id("M-0007"),
        at: "2026-12-17T10:35:20+00:00".parse().unwrap(),
        name: "dev-8".into(),
        address: "developer".into(),
        text: "Which base?  \n\n".into(),
        notice: true,
        ..sent(7, 0, "local_a", &["local_b", "local_c"])
    };
    let offer = Sent {
        id: id("M-0008"),
        at: "2026-12-17T10:36:00+00:00".parse().unwrap(),
        name: String::new(),
        text: "Offer: row M.".into(),
        offer: true,
        ..sent(8, 0, WATCHER, &["local_b"])
    };
    let said = Sent {
        id: id("M-0009"),
        at: "2026-12-17T10:37:00+00:00".parse().unwrap(),
        name: "dev-5".into(),
        address: "G-0002".into(),
        text: "I agree.".into(),
        meeting: Some("G-0002".parse().unwrap()),
        ..sent(9, 0, "local_c", &["local_b"])
    };
    [notice, offer, said]
}

fn label(member: &str) -> String {
    match member {
        "local_b" => "dev-1".into(),
        "local_c" => "dev-5".into(),
        other => other.into(),
    }
}

#[test]
fn a_message_shows_its_head_its_trimmed_text_and_a_meeting_s_reply_command() {
    let [notice, offer, said] = shown();
    assert_eq!(
        notice.show(label, "/x/co"),
        "M-0007 from dev-8 to developer (dev-1, dev-5) at 2026-12-17T10:35:20+00:00 (notice: no answer needed)\n\
         Which base?\n"
    );
    assert_eq!(
        offer.show(label, "/x/co"),
        "M-0008 from co-watch to local_b (dev-1) at 2026-12-17T10:36:00+00:00 (offer: take it or leave it, no answer \
         needed)\nOffer: row M.\n"
    );
    assert_eq!(
        said.show(label, "/x/co"),
        "M-0009 from dev-5 to G-0002 (dev-1) at 2026-12-17T10:37:00+00:00\nI agree.\nreply to its sender: /x/co msg \
         send dev-5 --body-file -\n"
    );
    let moved = Sent {
        moved_from: Some("local_c".into()),
        ..notice
    };
    let head = moved.show(label, "/x/co");
    assert!(
        head.contains(" (notice: no answer needed) (moved from dev-5, who had not begun it)\n"),
        "{head}"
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
}
