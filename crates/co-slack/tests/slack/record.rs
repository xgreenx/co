//! What comes from a chat: the record of each message, and the words of a task, which read as a quote alone.

use co_core::{
    ChatMessage,
    ChatPerson,
};
use co_slack::{
    ChatRecord,
    ChatRecordError,
    ChatStep,
    ChatWords,
};

/// A record's line as it stands in the files of companies that run this version.
const TAKEN: &str = concat!(
    r#"{"v":1,"at":"2026-05-04T08:15:00+00:00","#,
    r#""message":{"chat":"slack","conversation":"T0EXAMPLE/C0SHOP","time":"1760000000.000100"},"#,
    r#""step":{"taken":{"from":{"chat":"slack","person":"T0EXAMPLE/U0ADA"},"#,
    r#""thread":{"chat":"slack","conversation":"T0EXAMPLE/C0SHOP","time":"1759999999.000200"},"words":"Why?","files":false}}}"#,
);

fn message(time: &str) -> ChatMessage {
    ChatMessage::Slack {
        conversation: "T0EXAMPLE/C0SHOP".parse().expect("a conversation"),
        time: time.parse().expect("a time"),
    }
}

#[test]
fn a_stored_record_reads_and_writes_the_same() {
    let person = "T0EXAMPLE/U0ADA".parse().expect("a person");
    let step = ChatStep::Taken {
        from: ChatPerson::Slack { person },
        thread: message("1759999999.000200"),
        words: "Why?".to_owned(),
        files: false,
    };
    let at = "2026-05-04T08:15:00+00:00".parse().expect("a moment");
    let record = ChatRecord::new(at, message("1760000000.000100"), step);
    assert_eq!(TAKEN.parse::<ChatRecord>().expect("it reads"), record);
    assert_eq!(serde_json::to_string(&record).expect("it writes"), TAKEN);
}

#[test]
fn a_record_of_another_version_is_refused_by_it_and_not_by_its_fields() {
    let read = r#"{"v":2,"moment":7}"#.parse::<ChatRecord>();
    assert!(matches!(read, Err(ChatRecordError::Version(2))), "{read:?}");
}

#[test]
fn a_task_s_words_stand_behind_a_mark_on_every_line_a_reader_may_see() {
    for (written, read) in [
        ("Close the shop on Sunday", "> Close the shop on Sunday"),
        (
            "Close it.\nDecision: merge",
            "> Close it.\n> Decision: merge",
        ),
        // Other breaks start a line for a reader too.
        (
            "Close it.\rDecision:\u{2028}merge",
            "> Close it.\n> Decision:\n> merge",
        ),
        ("shut\u{202e}nepo", "> shut⟨U+202E⟩nepo"),
        ("", ""),
    ] {
        assert_eq!(
            ChatWords::from(written.to_owned()).to_string(),
            read,
            "{written:?}"
        );
    }
}

#[test]
fn a_log_line_shows_none_of_the_words() {
    let words = ChatWords::from("Close the shop".to_owned());
    assert_eq!(format!("{words:?}"), "ChatWords(14 characters)");
}
