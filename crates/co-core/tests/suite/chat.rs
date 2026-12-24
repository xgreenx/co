//! The words of a task from a chat: they read as a quote alone.

use co_core::ChatWords;

#[test]
fn a_task_s_words_stand_behind_a_mark_on_every_line_a_reader_may_see() {
    for (written, read) in [
        ("Close the shop on Sunday", "> Close the shop on Sunday"),
        ("Close it.\nDecision: merge", "> Close it.\n> Decision: merge"),
        // Other breaks start a line for a reader too.
        ("Close it.\rDecision:\u{2028}merge", "> Close it.\n> Decision:\n> merge"),
        ("shut\u{202e}nepo", "> shut⟨U+202E⟩nepo"),
        ("", ""),
    ] {
        assert_eq!(ChatWords::from(written.to_owned()).to_string(), read, "{written:?}");
    }
}

#[test]
fn a_log_line_shows_none_of_the_words() {
    let words = ChatWords::from("Close the shop".to_owned());
    assert_eq!(format!("{words:?}"), "ChatWords(14 characters)");
}
