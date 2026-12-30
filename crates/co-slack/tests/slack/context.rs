//! Which messages the talk before another holds.

use co_core::ChatMessage;
use co_slack::TalkBefore;

fn message(channel: &str, seconds: u32) -> ChatMessage {
    ChatMessage::Slack {
        conversation: format!("T0EXAMPLE/{channel}").parse().expect("a channel"),
        time: format!("{seconds}.000100").parse().expect("a time"),
    }
}

/// Breaks: go by a message's own thread, which its name does not tell; leave out the thread's first message; or read a place
/// further back or less far than the talk before a new thread goes.
#[test]
fn a_talk_holds_what_was_written_in_its_stretch_of_the_conversation() {
    const HOUR: u32 = 3600;
    const ASKED: u32 = 1_766_000_000;
    const BEGAN: u32 = ASKED - 100 * HOUR;
    let new = ASKED;
    for (thread, written, channel, holds) in [
        (BEGAN, BEGAN, "C0TEAM", true),
        (BEGAN, BEGAN - 1, "C0TEAM", false),
        (BEGAN, ASKED - 1, "C0TEAM", true),
        (BEGAN, ASKED, "C0TEAM", false),
        (BEGAN, ASKED + 1, "C0TEAM", false),
        (BEGAN, ASKED - 1, "C0SHOP", false),
        (new, ASKED - 23 * HOUR, "C0TEAM", true),
        (new, ASKED - 24 * HOUR, "C0TEAM", true),
        (new, ASKED - 25 * HOUR, "C0TEAM", false),
        (new, ASKED, "C0TEAM", false),
    ] {
        let talk = TalkBefore {
            message: message("C0TEAM", ASKED),
            thread: message("C0TEAM", thread),
        };
        let other = message(channel, written);
        assert_eq!(talk.holds(&other), holds, "{thread}, {other:?}");
    }
}
