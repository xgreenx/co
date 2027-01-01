//! Which messages the talk before another holds.

use co_core::ChatMessage;
use co_slack::{
    TalkBefore,
    Threaded,
};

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

/// Breaks: go by the time alone where the thread is known; or by the thread where a new one begins, whose place shows a reply
/// that was also sent to the channel.
#[test]
fn a_reply_whose_thread_is_known_stood_in_that_one_alone() {
    let time = |seconds: u32| format!("{seconds}.000100").parse().expect("a time");
    const ASKED: u32 = 1_766_000_009;
    let (first, second, written) = (ASKED - 8, ASKED - 7, ASKED - 1);
    for (own, thread, stood) in [
        (Some(first), first, true),
        (Some(first), second, false),
        (Some(first), ASKED, true),
        (None, second, true),
    ] {
        let reply = Threaded {
            message: message("C0TEAM", written),
            thread: own.map(time),
        };
        let talk = TalkBefore {
            message: message("C0TEAM", ASKED),
            thread: message("C0TEAM", thread),
        };
        assert_eq!(reply.stood_in(&talk), stood, "{own:?} in {thread}");
    }
}
