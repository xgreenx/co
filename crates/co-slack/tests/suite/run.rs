//! The application at work: nothing said to it is lost over a break, and nothing holds the rest up.

use std::fs;
use std::sync::Arc;
use std::sync::mpsc::sync_channel;
use std::thread;
use std::time::Duration;

use co_core::{ChatPerson, ChatStep};
use co_reader::Ask;
use co_slack::{Attendant, Heard, NEWS, NewsId, Patience, TaskNews, TaskNewsKind};
use jiff::{SignedDuration, Timestamp};
use tungstenite::Message;

use crate::made_up::{MadeUp, Reply};
use crate::office::{FAILED, Office, POSTED, Post, at, attendant, heard, slack};

const EMPTY: Reply = Reply(200, "", r#"{"ok":true,"messages":[]}"#);
/// What was said in the channel after its first and its second message.
const SINCE_FIRST: &str = "conversations.history?channel=C0SHOP&oldest=1760000000%2E000100&limit=200";
const SINCE_SECOND: &str = "conversations.history?channel=C0SHOP&oldest=1760000001%2E000100&limit=200";

type Desk = Arc<Attendant<&'static Office, &'static Office>>;

/// An application with `office` behind it. The threads it starts outlive the test, and so does the office.
fn desk(slack: &MadeUp, office: Office) -> Desk {
    Arc::new(attendant(slack, Box::leak(Box::new(office))))
}

/// Lets `desk` work.
fn start(slack: &MadeUp, desk: &Desk) {
    let patience = Patience {
        quiet: Duration::from_secs(60),
        first: Duration::from_millis(5),
        most: Duration::from_millis(50),
    };
    let (desk, folder) = (Arc::clone(desk), slack.folder().to_owned());
    thread::spawn(move || desk.run(&folder, patience));
}

/// The next post.
fn post(slack: &MadeUp) -> Post {
    loop {
        let call = slack.heard();
        if call.line == "POST /api/chat.postMessage" {
            return serde_json::from_str(&call.body).expect("a post");
        }
    }
}

/// The frame that brings a task Ada gives `seconds` after the first message.
fn mention(seconds: u32) -> Message {
    let time = 1_760_000_000 + seconds;
    Message::text(format!(
        r#"{{"envelope_id":"e-{seconds}","type":"events_api","payload":{{"type":"event_callback","team_id":"T0EXAMPLE",
        "event":{{"type":"app_mention","user":"U0ADA","text":"<@U0BOT> Task: paint","ts":"{time}.000100","channel":"C0SHOP"}}}}}}"#
    ))
}

/// Break: end when Slack wants a new connection.
#[test]
fn a_new_connection_takes_the_place_of_the_old_one() {
    let slack = slack(&[(SINCE_FIRST, &[EMPTY])]);
    start(&slack, &desk(&slack, Office::that_reads(Ask::Task)));
    let mut first = slack.socket();
    first.send(mention(0)).expect("sent");
    assert_eq!(post(&slack).thread_ts.as_deref(), Some("1760000000.000100"));
    let refresh = r#"{"type":"disconnect","reason":"refresh_requested"}"#;
    first.send(Message::text(refresh)).expect("sent");
    slack.socket().send(mention(1)).expect("sent");
    assert_eq!(post(&slack).thread_ts.as_deref(), Some("1760000001.000100"));
}

/// Break: look through the channels alone, or hear what comes now first.
#[test]
fn what_was_said_in_the_meantime_is_heard_in_channel_and_thread() {
    let ago = |seconds| {
        let time = Timestamp::now() - SignedDuration::from_secs(seconds);
        format!("{}.000100", time.as_second())
    };
    let (first, second, third) = (ago(60), ago(50), ago(40));
    let said = |time: &str, thread: &str| -> &'static [Reply] {
        let body = format!(
            r#"{{"ok":true,"messages":[{{"type":"message","user":"U0ADA","text":"<@U0BOT> Task: paint","ts":"{time}","thread_ts":"{thread}"}}]}}"#
        );
        vec![Reply(200, "", body.leak())].leak()
    };
    let dotless = first.replace('.', "%2E");
    let history = format!("conversations.history?channel=C0SHOP&oldest={dotless}&limit=200");
    let replies = format!(
        "conversations.replies?channel=C0SHOP&ts={dotless}&limit=200&include_all_metadata=true&oldest={dotless}"
    );
    let slack = slack(&[
        (history.leak(), said(&second, &second)),
        (replies.leak(), said(&third, &first)),
    ]);
    let desk = desk(&slack, Office::that_reads(Ask::Task));
    let time = first.parse().expect("a time");
    let before = Heard {
        time,
        thread: time,
        ..heard("U0ADA", "Task: paint", 0)
    };
    let done = ChatStep::Done { answer: None };
    desk.book().take(&before, at(0)).expect("taken");
    desk.book().step(&before.message(), done, at(0)).expect("a step");
    start(&slack, &desk);
    let threads = [post(&slack), post(&slack)].map(|post| post.thread_ts);
    assert_eq!(threads, [Some(second), Some(first)]);
}

/// Break: give up after the first failure.
#[test]
fn a_post_that_fails_goes_out_later() {
    let slack = slack(&[("chat.postMessage", &[FAILED, POSTED])]);
    start(&slack, &desk(&slack, Office::that_reads(Ask::Task)));
    let mut socket = slack.socket();
    socket.send(mention(0)).expect("sent");
    let first = post(&slack);
    assert_eq!(post(&slack), first);
    socket.send(mention(1)).expect("sent");
    assert_eq!(post(&slack).thread_ts.as_deref(), Some("1760000001.000100"));
}

/// Break: leave out what a death left unfinished, or try a message for ever whose channel is gone.
#[test]
fn what_was_unfinished_is_settled_and_a_gone_channel_holds_nothing_up() {
    const GONE: Reply = Reply(200, "", r#"{"ok":false,"error":"channel_not_found"}"#);
    let slack = slack(&[
        ("conversations.info?channel=C0GONE", &[GONE]),
        (
            "conversations.history?channel=C0GONE&oldest=1760000000%2E000100&limit=200",
            &[GONE],
        ),
        (SINCE_SECOND, &[EMPTY]),
    ]);
    let desk = desk(&slack, Office::that_reads(Ask::Task));
    let gone = Heard {
        conversation: "T0EXAMPLE/C0GONE".parse().expect("a channel"),
        ..heard("U0ADA", "Task: paint", 0)
    };
    let now = Timestamp::now().into();
    desk.book().take(&gone, now).expect("taken");
    desk.book().take(&heard("U0ADA", "Task: paint", 1), now).expect("taken");
    start(&slack, &desk);
    assert_eq!(post(&slack).thread_ts.as_deref(), Some("1760000001.000100"));
    let end = desk.book().steps(&gone.message()).last().map(|end| end.step.clone());
    assert_eq!(end, Some(ChatStep::Done { answer: None }));
    // The catching up went on past the channel that is gone.
    slack.socket().send(mention(2)).expect("sent");
    assert_eq!(post(&slack).thread_ts.as_deref(), Some("1760000002.000100"));
}

/// Break: ask for all news after each start.
#[test]
fn news_goes_on_after_the_newest_that_was_told() {
    let slack = slack(&[]);
    fs::write(slack.folder().join(NEWS), "6").expect("a file");
    let ((asks, asked), (gives, given)) = (sync_channel(1), sync_channel(1));
    let office = Office::that_reads(Ask::Task);
    *office.news.lock().expect("the news") = Some((asks, given));
    start(&slack, &desk(&slack, office));
    assert_eq!(asked.recv().expect("a question"), Some(NewsId(6)));
    let first = heard("U0ADA", "", 0);
    let news = TaskNews {
        id: NewsId(7),
        thread: first.message(),
        from: ChatPerson::Slack { person: first.from },
        what: TaskNewsKind::Done,
    };
    gives.send(news).expect("given");
    assert_eq!(post(&slack).text, "It is done.");
    assert_eq!(asked.recv().expect("a question"), Some(NewsId(7)));
    assert_eq!(fs::read_to_string(slack.folder().join(NEWS)).expect("a file"), "7");
}
