//! What stands in Slack already: the talk before a question, the application's own post, and what was missed.

use co_core::{
    ChatMessage,
    SlackConversation,
    SlackTime,
};
use co_slack::{
    Heard,
    Remark,
    Speaker,
    Spot,
};

use crate::made_up::{
    MadeUp,
    Reply,
    own,
};

const REPLIES: &str = "conversations.replies?channel=C0SHOP&ts=1760000000%2E000100&limit=200&include_all_metadata=true";
/// Ada asks, a program without a user speaks, the application answers, somebody copies its mark, Ada mentions it.
const THREAD: Reply = Reply(
    200,
    "",
    r#"{"ok":true,"messages":[
        {"type":"message","user":"U0ADA","text":"Is x &lt; y?","ts":"1760000000.000100","thread_ts":"1760000000.000100"},
        {"type":"message","subtype":"bot_message","bot_id":"B0ELSE","text":"It broke","ts":"1760000001.000100",
         "metadata":{"event_type":"else","event_payload":{"mark":7}}},
        {"type":"message","user":"U0EVE","text":"Me too","ts":"1760000002.000100",
         "metadata":{"event_type":"company_answer","event_payload":{"mark":"a-mark"}}},
        {"type":"message","user":"U0BOT","bot_id":"B0BOT","app_id":"A0BOT","text":"It is.","ts":"1760000003.000100",
         "metadata":{"event_type":"company_answer","event_payload":{"mark":"a-mark"}}},
        {"type":"message","user":"U0ADA","text":"<@U0BOT> since when?","ts":"1760000004.000100","thread_ts":"1760000000.000100"}
    ]}"#,
);

fn shop() -> SlackConversation {
    "T0EXAMPLE/C0SHOP".parse().expect("a channel")
}

fn time(seconds: u32) -> SlackTime {
    format!("176000000{seconds}.000100")
        .parse()
        .expect("a time")
}

#[test]
fn a_question_comes_with_the_talk_before_it() {
    let slack = MadeUp::with(&[(REPLIES, &[THREAD])]);
    let heard = Heard {
        conversation: shop(),
        time: time(3),
        thread: time(0),
        from: "T0EXAMPLE/U0ADA".parse().expect("a person"),
        words: "since when?".to_owned(),
        files: false,
    };
    let other = |user: &str| {
        Speaker::Other(format!("T0EXAMPLE/{user}").parse().expect("a person"))
    };
    let expected = [
        (0, other("U0ADA"), "Is x < y?"),
        (1, Speaker::Program, "It broke"),
        (2, other("U0EVE"), "Me too"),
    ]
    .map(|(second, by, words)| Remark {
        time: time(second),
        by,
        words: words.to_owned(),
        files: Vec::new(),
        passed_on: None,
    });
    assert_eq!(
        slack.slack().talk(&heard, &own()).expect("the talk").before,
        expected
    );
    let after = Heard {
        time: time(4),
        ..heard
    };
    let talk = slack.slack().talk(&after, &own()).expect("the talk");
    assert_eq!(
        talk.before.last().map(|remark| &remark.by),
        Some(&Speaker::Own)
    );
}

/// Break: look at the mark alone, and somebody else's post counts as the application's answer.
#[test]
fn the_application_finds_its_own_post_by_its_mark() {
    let slack = MadeUp::with(&[(REPLIES, &[THREAD])]);
    let posted = |mark: &str| {
        let spot = Spot {
            conversation: shop(),
            thread: time(0),
            mark: mark.to_owned(),
        };
        slack.slack().posted(&spot, &own()).expect("the thread")
    };
    let expected = ChatMessage::Slack {
        conversation: shop(),
        time: time(3),
    };
    assert_eq!(posted("a-mark"), Some(expected));
    assert_eq!(posted("another"), None);
}

/// Break: refuse an edited message in a list too, and a question corrected meanwhile gets no answer.
#[test]
fn what_was_said_to_it_while_it_was_away_comes_the_oldest_first() {
    let page = Reply(
        200,
        "",
        r#"{"ok":true,"messages":[
            {"type":"message","user":"U0ADA","text":"<@U0BOT> second","ts":"1760000005.000100",
             "edited":{"user":"U0ADA","ts":"1760000006.000000"}},
            {"type":"message","user":"U0EVE","text":"to the others","ts":"1760000004.000100"},
            {"type":"message","user":"U0ELSE","bot_id":"B0ELSE","text":"<@U0BOT> a program","ts":"1760000003.000100"},
            {"type":"message","user":"U0ADA","text":"<@U0BOT> first","ts":"1760000002.000100"}
        ],"response_metadata":{"next_cursor":""}}"#,
    );
    let slack = MadeUp::with(&[(
        "conversations.history?channel=C0SHOP&oldest=1760000001%2E000100&limit=200",
        &[page],
    )]);
    let missed = slack
        .slack()
        .missed(&shop(), time(1), &own())
        .expect("the channel");
    let words: Vec<&str> = missed.iter().map(|heard| heard.words.as_str()).collect();
    assert_eq!(words, ["first", "second"]);
}

#[test]
fn a_thread_gives_what_came_after_the_last_word_heard_there() {
    let slack = MadeUp::with(&[(
        "conversations.replies?channel=C0SHOP&ts=1760000000%2E000100&limit=200&include_all_metadata=true&oldest=1760000001%2E000100",
        &[THREAD],
    )]);
    let missed = slack
        .slack()
        .missed_in((&shop(), time(0)), time(1), &own())
        .expect("the thread");
    let [heard] = &missed[..] else {
        panic!("{missed:?}")
    };
    assert_eq!(
        (heard.words.as_str(), heard.thread),
        ("since when?", time(0))
    );
}
