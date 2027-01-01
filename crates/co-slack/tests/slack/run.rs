//! The application at work: nothing said to it is lost over a break, and nothing holds the rest up.

use std::{
    fs,
    sync::{
        Arc,
        mpsc::sync_channel,
    },
    thread,
    time::Duration,
};

use co_core::ChatPerson;
use co_reader::Ask;
use co_slack::{
    Attendant,
    ChatStep,
    Heard,
    MISSED,
    NEWS,
    News,
    NewsId,
    NewsKind,
    Patience,
    TaskNews,
    TaskNewsKind,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use tungstenite::Message;

use crate::{
    made_up::{
        MadeUp,
        Reply,
    },
    office::{
        FAILED,
        Office,
        POSTED,
        Post,
        UNREADABLE,
        heard,
        slack,
    },
};

const EMPTY: Reply = Reply(200, "", r#"{"ok":true,"messages":[]}"#);
/// What was said in the channel after its first and its second message.
const SINCE_FIRST: &str =
    "conversations.history?channel=C0SHOP&oldest=1760000000%2E000100&limit=200";
const SINCE_SECOND: &str =
    "conversations.history?channel=C0SHOP&oldest=1760000001%2E000100&limit=200";

type Desk = Arc<Attendant<&'static Office, &'static Office>>;

impl MadeUp {
    /// An application with `office` behind it. The threads it starts outlive the test, and so does the office.
    fn desk(&self, office: Office) -> Desk {
        Arc::new(self.attendant(Box::leak(Box::new(office))))
    }

    /// Lets `desk` work.
    fn start(&self, desk: &Desk) {
        let patience = Patience {
            quiet: Duration::from_secs(60),
            first: Duration::from_millis(5),
            most: Duration::from_millis(50),
        };
        let (desk, folder) = (Arc::clone(desk), self.folder().to_owned());
        tracing_subscriber::fmt().with_test_writer().try_init().ok();
        thread::spawn(move || {
            let Err(error) = desk.run(&folder, patience);
            tracing::error!(%error, "it ended");
        });
    }

    /// The next post.
    fn post(&self) -> Post {
        loop {
            let call = self.heard();
            if call.line == "POST /api/chat.postMessage" {
                return serde_json::from_str(&call.body).expect("a post");
            }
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
    slack.start(&slack.desk(Office::that_reads(Ask::Task)));
    let mut first = slack.socket();
    first.send(mention(0)).expect("sent");
    assert_eq!(slack.post().thread_ts.as_deref(), Some("1760000000.000100"));
    let refresh = r#"{"type":"disconnect","reason":"refresh_requested"}"#;
    first.send(Message::text(refresh)).expect("sent");
    let mut socket = slack.socket();
    socket.send(mention(1)).expect("sent");
    assert_eq!(slack.post().thread_ts.as_deref(), Some("1760000001.000100"));
}

/// The time `seconds` ago, as Slack writes it.
fn ago(seconds: i64) -> String {
    let time = Timestamp::now() - SignedDuration::from_secs(seconds);
    format!("{}.000100", time.as_second())
}

/// A list that holds the task Ada gave at `time` in `thread`.
fn said(time: &str, thread: &str) -> Reply {
    let body = format!(
        r#"{{"ok":true,"messages":[{{"type":"message","user":"U0ADA","text":"<@U0BOT> Task: paint","ts":"{time}","thread_ts":"{thread}"}}]}}"#
    );
    Reply(200, "", body.leak())
}

/// What stands in the channel, or in its thread that began at `thread`, after `last`.
fn since(thread: Option<&str>, last: &str) -> &'static str {
    since_in("C0SHOP", thread, last)
}

/// What stands in `place`, or in its thread that began at `thread`, after `last`.
fn since_in(place: &str, thread: Option<&str>, last: &str) -> &'static str {
    let asked = match thread {
        None => format!("conversations.history?channel={place}&oldest={last}&limit=200"),
        Some(thread) => format!(
            "conversations.replies?channel={place}&ts={thread}&limit=200&include_all_metadata=true&oldest={last}"
        ),
    };
    asked
        .replace('.', "%2E")
        .replace("conversations%2E", "conversations.")
        .leak()
}

/// The application before the start of a test.
trait HeardBefore {
    /// It heard a task at `time`, and answered it or not.
    fn heard_at(&self, time: &str, is_answered: bool) {
        self.heard_in("C0SHOP", time, is_answered);
    }

    /// It heard a task at `time` in `place`, and answered it or not.
    fn heard_in(&self, place: &str, time: &str, is_answered: bool);
}

impl HeardBefore for Attendant<&Office, &Office> {
    fn heard_in(&self, place: &str, time: &str, is_answered: bool) {
        let time = time.parse().expect("a time");
        let before = Heard {
            conversation: format!("T0EXAMPLE/{place}").parse().expect("a place"),
            time,
            thread: time,
            ..heard("U0ADA", "Task: paint", 0)
        };
        let now = Timestamp::now().into();
        let answer = is_answered.then(|| heard("U0BOT", "", 0).message());
        self.book().take(&before, now).expect("taken");
        let done = ChatStep::Done { answer };
        self.book()
            .step(&before.message(), done, now)
            .expect("a step");
    }
}

/// Break: look through the channels alone.
#[test]
fn what_was_said_in_the_meantime_is_heard_in_channel_and_thread() {
    let (first, second, third) = (ago(60), ago(50), ago(40));
    let slack = slack(&[
        (since(None, &first), &[said(&second, &second)]),
        (since(Some(&first), &first), &[said(&third, &first)]),
    ]);
    let desk = slack.desk(Office::that_reads(Ask::Task));
    desk.heard_at(&first, true);
    slack.start(&desk);
    let threads = [slack.post(), slack.post()].map(|post| post.thread_ts);
    assert_eq!(threads, [Some(second), Some(first)]);
}

/// Breaks: hear a message that was forgotten while nobody listened, as a question or as a cancel; or take its name for the last
/// one heard in its place, and what was said before it is lost.
#[test]
fn a_message_forgotten_in_the_meantime_is_never_read() {
    let (first, second, third) = (ago(60), ago(50), ago(40));
    for (ask, words) in [
        (Ask::Question, "When is it shut?"),
        (Ask::Cancel, "Leave it"),
    ] {
        let both = format!(
            r#"{{"ok":true,"messages":[{{"type":"message","user":"U0ADA","text":"<@U0BOT> {words}","ts":"{third}"}},{{"type":"message","user":"U0ADA","text":"<@U0BOT> Task: paint","ts":"{second}"}}]}}"#
        );
        let slack = slack(&[
            (since(None, &first), &[Reply(200, "", both.leak())]),
            (since(Some(&first), &first), &[EMPTY]),
        ]);
        let desk = slack.desk(Office::that_reads(ask));
        desk.heard_at(&first, true);
        let forgotten = Heard {
            time: third.parse().expect("a time"),
            ..heard("U0ADA", words, 0)
        }
        .message();
        let news = News {
            id: NewsId(1),
            what: NewsKind::Forget {
                message: forgotten.clone(),
            },
        };
        desk.tell(&news, Timestamp::now().into())
            .expect("forgotten");
        slack.start(&desk);
        // Both came with one look, and the later one would have been heard by the answer to the other.
        assert_eq!(slack.post().thread_ts, Some(second.clone()));
        let book = desk.book();
        let steps: Vec<_> = book.steps(&forgotten).iter().map(|one| &one.step).collect();
        assert_eq!(steps, [&ChatStep::Forgotten], "{words}");
    }
}

/// Break: begin with the first thread again after a refusal, or look through one that was met with silence.
#[test]
fn a_limit_of_slacks_makes_nothing_be_looked_through_twice() {
    const BUSY: Reply = Reply(429, "Retry-After: 0\r\n", "");
    let times = [ago(60), ago(50), ago(40)];
    let silent = ago(30);
    let [first, second, third] = &times;
    let slack = slack(&[
        (since(None, &silent), &[EMPTY]),
        (since(Some(first), first), &[said(&ago(20), first)]),
        (since(Some(second), second), &[BUSY, said(&ago(19), second)]),
        (since(Some(third), third), &[said(&ago(18), third)]),
    ]);
    let desk = slack.desk(Office::that_reads(Ask::Task));
    for time in &times {
        desk.heard_at(time, true);
    }
    desk.heard_at(&silent, false);
    slack.start(&desk);
    let (mut looks, mut posts) = (0, Vec::new());
    while posts.len() < times.len() {
        let call = slack.heard();
        looks += usize::from(call.line.contains("&oldest="));
        if call.line == "POST /api/chat.postMessage" {
            let post: Post = serde_json::from_str(&call.body).expect("a post");
            posts.extend(post.thread_ts);
        }
    }
    assert_eq!(posts, times);
    // The channel, each thread, and one of them again.
    assert_eq!(looks, 5);
}

/// Break: count a right the application lacks as what every call meets, and try the place again first.
#[test]
fn a_place_the_application_may_not_read_holds_no_other_up() {
    let (first, second, third) = (ago(60), ago(50), ago(40));
    let slack = slack(&[
        (since_in("C0GROUP", None, &first), &[UNREADABLE]),
        (since_in("C0GROUP", Some(&first), &first), &[UNREADABLE]),
        (since(None, &second), &[said(&third, &third)]),
        (since(Some(&second), &second), &[EMPTY]),
    ]);
    let desk = slack.desk(Office::that_reads(Ask::Task));
    desk.heard_in("C0GROUP", &first, true);
    desk.heard_at(&second, true);
    slack.start(&desk);
    let (mut looks, mut posts) = (Vec::new(), Vec::new());
    while looks.len() < 4 || posts.is_empty() {
        let call = slack.heard();
        if call.line.contains("&oldest=") {
            looks.push(call.line.contains("channel=C0GROUP"));
            assert!(
                looks.len() <= 4,
                "a place is asked again and holds the others up"
            );
        }
        if call.line == "POST /api/chat.postMessage" {
            let post: Post = serde_json::from_str(&call.body).expect("a post");
            posts.push(post.thread_ts);
        }
    }
    // Four looks for two places and two threads: none was asked for twice.
    looks.sort_unstable();
    assert_eq!(looks, [false, false, true, true]);
    assert_eq!(posts, [Some(third)]);
}

/// Break: pass a place over for a word that every call meets, and what was missed there is lost.
#[test]
fn a_token_that_expired_drops_nothing_that_was_missed() {
    const EXPIRED: Reply = Reply(200, "", r#"{"ok":false,"error":"token_expired"}"#);
    let (first, second) = (ago(60), ago(50));
    // More refusals than an answer that does not read is given.
    let answers = [
        EXPIRED,
        EXPIRED,
        EXPIRED,
        EXPIRED,
        EXPIRED,
        EXPIRED,
        EXPIRED,
        said(&second, &second),
    ];
    let slack = slack(&[
        (since(None, &first), &answers),
        (since(Some(&first), &first), &[EMPTY]),
    ]);
    let desk = slack.desk(Office::that_reads(Ask::Task));
    desk.heard_at(&first, true);
    slack.start(&desk);
    assert_eq!(slack.post().thread_ts, Some(second));
}

/// Break: listen only once all is looked through, or forget in a death what was not.
#[test]
fn what_is_pushed_is_heard_while_the_rest_waits() {
    const BUSY: Reply = Reply(429, "Retry-After: 3600\r\n", "");
    let first = ago(60);
    let slack = slack(&[(since(None, &first), &[BUSY])]);
    let desk = slack.desk(Office::that_reads(Ask::Task));
    desk.heard_at(&first, true);
    slack.start(&desk);
    let mut socket = slack.socket();
    socket.send(mention(1)).expect("sent");
    assert_eq!(slack.post().thread_ts.as_deref(), Some("1760000001.000100"));
    let waits = fs::read_to_string(slack.folder().join(MISSED)).expect("a file");
    assert_eq!(
        waits.matches(&format!(r#""last":"{first}""#)).count(),
        2,
        "{waits}"
    );
}

/// Break: give up after the first failure.
#[test]
fn a_post_that_fails_goes_out_later() {
    let slack = slack(&[("chat.postMessage", &[FAILED, POSTED])]);
    slack.start(&slack.desk(Office::that_reads(Ask::Task)));
    let mut socket = slack.socket();
    socket.send(mention(0)).expect("sent");
    let first = slack.post();
    assert_eq!(slack.post(), first);
    socket.send(mention(1)).expect("sent");
    assert_eq!(slack.post().thread_ts.as_deref(), Some("1760000001.000100"));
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
    let desk = slack.desk(Office::that_reads(Ask::Task));
    let gone = Heard {
        conversation: "T0EXAMPLE/C0GONE".parse().expect("a channel"),
        ..heard("U0ADA", "Task: paint", 0)
    };
    let now = Timestamp::now().into();
    desk.book().take(&gone, now).expect("taken");
    desk.book()
        .take(&heard("U0ADA", "Task: paint", 1), now)
        .expect("taken");
    slack.start(&desk);
    assert_eq!(slack.post().thread_ts.as_deref(), Some("1760000001.000100"));
    let end = desk
        .book()
        .steps(&gone.message())
        .last()
        .map(|end| end.step.clone());
    assert_eq!(end, Some(ChatStep::Done { answer: None }));
    // The catching up went on past the channel that is gone.
    let mut socket = slack.socket();
    socket.send(mention(2)).expect("sent");
    assert_eq!(slack.post().thread_ts.as_deref(), Some("1760000002.000100"));
}

/// Break: ask for all news after each start, or try what Slack refuses for good again.
#[test]
fn news_goes_on_after_the_newest_and_past_one_that_reaches_nobody() {
    const LOCKED: Reply = Reply(200, "", r#"{"ok":false,"error":"restricted_action"}"#);
    let thread = || Some("1760000000.000100".to_owned());
    let slack = slack(&[("chat.postMessage", &[LOCKED, LOCKED, POSTED])]);
    fs::write(slack.folder().join(NEWS), "6").expect("a file");
    let ((asks, asked), (gives, given)) = (sync_channel(1), sync_channel(1));
    let office = Office::that_reads(Ask::Task);
    *office.news.lock().expect("the news") = Some((asks, given));
    slack.start(&slack.desk(office));
    assert_eq!(asked.recv().expect("a question"), Some(NewsId(6)));
    let first = heard("U0ADA", "", 0);
    let news = |id| News {
        id: NewsId(id),
        what: NewsKind::Task(TaskNews {
            thread: first.message(),
            from: ChatPerson::Slack {
                person: first.from.clone(),
            },
            kind: TaskNewsKind::Done,
        }),
    };
    gives.send(news(7)).expect("given");
    assert_eq!(
        [slack.post(), slack.post()].map(|post| post.thread_ts),
        [thread(), None]
    );
    assert_eq!(asked.recv().expect("a question"), Some(NewsId(7)));
    assert_eq!(
        fs::read_to_string(slack.folder().join(NEWS)).expect("a file"),
        "7"
    );
    gives.send(news(8)).expect("given");
    assert_eq!(slack.post().thread_ts, thread());
    assert_eq!(asked.recv().expect("a question"), Some(NewsId(8)));
}
