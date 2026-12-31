//! The duty over chats that run on another model or effort than their role's: when the manager hears of one, and once.

use std::{
    collections::BTreeMap,
    fs,
};

use co_core::Effort;
use co_messages::messages::record::Wake;
use co_session::{
    course::Assigned,
    transcript::Transcript,
};
use co_watch::{
    astray::{
        Assigns,
        OffRole,
        OffRoleTold,
    },
    duty::{
        Duty,
        Tell,
    },
    safeguards::{
        Row,
        Staffed,
    },
};
use tempfile::TempDir;

const RIGHT: &str = "claude-opus-5-6";
const OTHER: &str = "claude-opus-4-8";
const REFUSED: &str = r#"{"type":"system","subtype":"model_refusal_fallback","timestamp":"2026-12-29T10:01:00Z"}"#;

/// One member whose current conversation is the file `now` of a folder.
struct Member {
    folder: TempDir,
    now: &'static str,
}

impl Staffed for Member {
    fn transcripts(&self) -> Vec<(String, Transcript)> {
        let path = self.folder.path().join(self.now);
        vec![("dev-1".to_owned(), Transcript::at(path))]
    }

    fn rows(&self, _: &str) -> Vec<Row> {
        Vec::new()
    }
}

/// What `dev-1` is to run on.
struct Medium;

impl Assigns for Medium {
    fn assigned(&self) -> BTreeMap<String, Assigned> {
        let assigned = Assigned {
            model: RIGHT.to_owned(),
            effort: Effort::Medium,
        };
        BTreeMap::from([("dev-1".to_owned(), assigned)])
    }
}

struct Watch {
    duty: OffRole<Member, Medium>,
    told: OffRoleTold,
}

impl Watch {
    fn new() -> Watch {
        let staff = Member {
            folder: tempfile::tempdir().expect("a folder"),
            now: "one.jsonl",
        };
        Watch {
            duty: OffRole {
                staff,
                assigns: Medium,
            },
            told: OffRoleTold::default(),
        }
    }

    /// What a pass tells once the current conversation holds `lines`.
    fn over(&mut self, lines: &[String]) -> Vec<Tell> {
        let Member { folder, now } = &self.duty.staff;
        fs::write(folder.path().join(now), lines.join("\n") + "\n")
            .expect("a transcript");
        let Ok(tells) = self.duty.pass(
            &mut self.told,
            "2026-12-29T11:00:00Z".parse().expect("a time"),
        );
        tells
    }
}

/// A call on `model`, `minute` minutes past ten.
fn call(model: &str, minute: u8) -> String {
    format!(
        r#"{{"type":"assistant","timestamp":"2026-12-29T10:{minute:02}:00Z","effort":"medium","message":{{"id":"msg_{minute}","model":"{model}"}}}}"#
    )
}

/// A conversation that a refusal moved at 10:02 and that still runs so at `minute`.
fn moved(minute: u8) -> Vec<String> {
    vec![
        call(RIGHT, 1),
        REFUSED.to_owned(),
        call(OTHER, 2),
        call(OTHER, minute),
    ]
}

#[test]
fn a_chat_that_stays_astray_is_told_once() {
    let mut watch = Watch::new();
    assert_eq!(watch.over(&moved(16)), []);
    let said = "dev-1: its chat runs on claude-opus-4-8 at medium effort, and its role on claude-opus-5-6 at medium \
                effort, since 2026-12-29 10:02 UTC: 2 calls in its conversation now. Right before, the safeguards refused an answer and Claude \
                Code changed the model. It was not set back by itself: change it in the app. You hear of it again only \
                once it runs on something else.";
    assert_eq!(
        watch.over(&moved(17)),
        [Tell::notice("manager", said, Wake::Now)]
    );
    assert_eq!(watch.over(&moved(40)), []);
}

#[test]
fn a_chat_that_falls_back_again_in_its_conversation_is_not_told_again() {
    let mut watch = Watch::new();
    assert_eq!(watch.over(&moved(20)).len(), 1);
    let mut lines = moved(20);
    lines.push(call(RIGHT, 21));
    assert_eq!(watch.over(&lines), []);
    lines.extend([call(OTHER, 22), call(OTHER, 50)]);
    assert_eq!(watch.over(&lines), []);
}

#[test]
fn another_model_and_another_conversation_after_a_right_one_are_news() {
    let mut watch = Watch::new();
    assert_eq!(watch.over(&moved(20)).len(), 1);
    let mut lines = moved(20);
    lines.push(call("claude-third", 21));
    assert_eq!(watch.over(&lines).len(), 1);

    watch.duty.staff.now = "two.jsonl";
    assert_eq!(watch.over(&[call(RIGHT, 1)]), []);
    assert_eq!(watch.over(&moved(20)).len(), 1);
}

/// Break: forget what was heard as a conversation begins that has no call yet.
#[test]
fn an_empty_conversation_is_no_news() {
    let mut watch = Watch::new();
    assert_eq!(watch.over(&moved(20)).len(), 1);
    watch.duty.staff.now = "two.jsonl";
    assert_eq!(watch.over(&[]), []);
    assert_eq!(watch.over(&[call(OTHER, 1), call(OTHER, 30)]), []);
}

/// Break: count the time anew in the conversation after a clear.
#[test]
fn a_clear_between_two_wrong_turns_ends_nothing() {
    let mut watch = Watch::new();
    assert_eq!(watch.over(&moved(10)), []);
    watch.duty.staff.now = "two.jsonl";
    assert_eq!(watch.over(&[call(OTHER, 12)]), []);
    let tells = watch.over(&[call(OTHER, 12), call(OTHER, 18)]);
    assert!(
        tells[0].text.contains("since 2026-12-29 10:02 UTC"),
        "{tells:?}"
    );
}

/// Break: count from the first time it strayed, though it ran right in between.
#[test]
fn a_chat_that_ran_right_in_between_counts_from_its_last_fall() {
    let mut watch = Watch::new();
    let mut lines = moved(4);
    assert_eq!(watch.over(&lines), []);
    lines.extend([call(RIGHT, 19), REFUSED.to_owned(), call(OTHER, 20)]);
    assert_eq!(watch.over(&lines), []);
    lines.push(call(OTHER, 35));
    let tells = watch.over(&lines);
    assert!(
        tells[0]
            .text
            .contains("since 2026-12-29 10:20 UTC: 2 calls"),
        "{tells:?}"
    );
}

/// Break: count from the conversation before, though the new one began right.
#[test]
fn a_new_conversation_that_began_right_counts_from_its_own_fall() {
    let mut watch = Watch::new();
    assert_eq!(watch.over(&moved(4)), []);
    watch.duty.staff.now = "two.jsonl";
    assert_eq!(watch.over(&[call(RIGHT, 19), call(OTHER, 20)]), []);
}
