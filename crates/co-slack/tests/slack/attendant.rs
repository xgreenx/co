//! What a message gets: an answer, a place at the team, one line, or silence; and nothing twice.

use std::{
    sync::mpsc::sync_channel,
    thread,
};

use co_core::{
    ChatMessage,
    ChatPerson,
};
use co_reader::{
    Ask,
    FileContent,
    GivenFile,
    LeftOut,
};
use co_slack::{
    Asked,
    Attendant,
    Before,
    Cancelled,
    ChatAsker,
    ChatContext,
    ChatStep,
    ChatTask,
    ChatWords,
    Handover,
    Heard,
    News,
    NewsId,
    NewsKind,
    QuestionNews,
    QuestionNewsKind,
    SaidBefore,
    Seen,
    SlackPlace,
    SlackStanding,
    TaskNews,
    TaskNewsKind,
    TeamQuestion,
    Unsettled,
};

use crate::{
    made_up::{
        MadeUp,
        Reply,
    },
    office::{
        ANSWERED,
        ASKED,
        DELETED,
        Did,
        FAILED,
        MEMBERS,
        Office,
        POSTED,
        Post,
        REPLIES,
        UNREADABLE,
        WITH_A_GUEST,
        at,
        heard,
        slack,
    },
};

fn asker(user: &str) -> ChatAsker {
    ChatAsker {
        person: ChatPerson::Slack {
            person: format!("T0EXAMPLE/{user}").parse().expect("a person"),
        },
        place: SlackPlace::Channel("T0EXAMPLE/C0SHOP".parse().expect("a channel")),
        standing: SlackStanding::Member,
    }
}

/// The application at a moment of the test.
trait SettlesAt {
    /// Takes `heard` into the record and settles it, `seconds` after the first message.
    fn settle_at(&self, heard: &Heard, seconds: i64) -> Result<(), Unsettled>;
}

impl SettlesAt for Attendant<&Office, &Office> {
    fn settle_at(&self, heard: &Heard, seconds: i64) -> Result<(), Unsettled> {
        self.book().take(heard, at(seconds)).expect("taken");
        self.settle(heard, at(seconds))
    }
}

impl MadeUp {
    /// What was posted since the last look.
    fn posts(&self) -> Vec<Post> {
        let calls = self.calls().into_iter();
        calls
            .filter(|call| call.line == "POST /api/chat.postMessage")
            .map(|call| serde_json::from_str(&call.body).expect("a post"))
            .collect()
    }

    /// The texts that were posted since the last look.
    fn said(&self) -> Vec<String> {
        self.posts().into_iter().map(|post| post.text).collect()
    }

    /// How often an answer was taken out of the channel since the last look.
    fn unsaid(&self) -> usize {
        let calls = self.calls().into_iter();
        calls
            .filter(|call| call.line == "POST /api/chat.delete")
            .count()
    }
}

/// A message that reaches the attendant.
trait Reaches {
    /// What its author is told where the model reads it as `ask`, `seconds` after the first message.
    fn told_as(&self, ask: Ask, seconds: i64) -> Vec<String>;

    /// The news that it is to be forgotten.
    fn forgotten(&self) -> News;

    /// The news of what became of it at the team.
    fn became(&self, kind: QuestionNewsKind) -> News;
}

impl Reaches for Heard {
    fn told_as(&self, ask: Ask, seconds: i64) -> Vec<String> {
        let (slack, office) = (slack(&[]), Office::that_reads(ask));
        slack
            .attendant(&office)
            .settle_at(self, seconds)
            .expect("settled");
        slack.said()
    }

    fn forgotten(&self) -> News {
        News {
            id: NewsId(8),
            what: NewsKind::Forget {
                message: self.message(),
            },
        }
    }

    fn became(&self, kind: QuestionNewsKind) -> News {
        News {
            id: NewsId(7),
            what: NewsKind::Question(QuestionNews {
                question: self.message(),
                thread: ChatMessage::Slack {
                    conversation: self.conversation.clone(),
                    time: self.thread,
                },
                from: ChatPerson::Slack {
                    person: self.from.clone(),
                },
                kind,
            }),
        }
    }
}

#[test]
fn a_question_is_answered_once_in_its_thread() {
    let (slack, office) = (slack(&[]), Office::that_reads(Ask::Question));
    let attendant = slack.attendant(&office);
    let question = heard("U0CAT", "When is it shut?", 0);
    attendant.settle_at(&question, 1).expect("settled");
    attendant.settle(&question, at(2)).expect("settled before");
    let post = Post {
        channel: "C0SHOP".to_owned(),
        thread_ts: Some("1760000000.000100".to_owned()),
        text: "At six.".to_owned(),
    };
    assert_eq!(slack.posts(), [post]);
    assert_eq!(office.did(), [Did::Sorted { in_task: false }, Did::Replied]);
}

/// Break: ask the team nothing about who wrote the words.
#[test]
fn a_task_goes_to_the_team_with_whoever_gave_it() {
    let (slack, office) = (slack(&[]), Office::that_reads(Ask::Question));
    let task = heard("U0ADA", "Task: paint the door", 0);
    slack
        .attendant(&office)
        .settle_at(&task, 1)
        .expect("settled");
    assert_eq!(slack.said(), ["Taken as a task."]);
    let handed = ChatTask {
        message: task.message(),
        thread: task.message(),
        by: asker("U0ADA"),
        words: ChatWords::from("Task: paint the door".to_owned()),
        context: ChatContext {
            seen: Seen::Place,
            ..ChatContext::default()
        },
        files: Vec::new(),
    };
    assert_eq!(office.did(), [Did::Handed(handed)]);
}

/// Break: hand over what the model reads as a task before the right to give one is looked at.
#[test]
fn whoever_may_only_ask_gives_no_task() {
    let (slack, office) = (slack(&[]), Office::that_reads(Ask::Task));
    let attendant = slack.attendant(&office);
    attendant
        .settle_at(&heard("U0CAT", "Task: paint the door", 0), 1)
        .expect("settled");
    attendant
        .settle_at(&heard("U0CAT", "Please paint the door", 1), 2)
        .expect("settled");
    let line = "I can answer questions here. Tasks come from the people named for that.";
    assert_eq!(slack.said(), [line, line]);
    assert_eq!(office.did(), [Did::Sorted { in_task: false }]);
}

/// Break: decide anew when a post fails.
#[test]
fn a_post_that_fails_costs_no_second_answer() {
    let slack = slack(&[("chat.postMessage", &[FAILED, POSTED])]);
    let office = Office::that_reads(Ask::Question);
    let attendant = slack.attendant(&office);
    let question = heard("U0ADA", "When is it shut?", 0);
    assert!(matches!(
        attendant.settle_at(&question, 1),
        Err(Unsettled::Slack(_))
    ));
    attendant.settle(&question, at(2)).expect("settled");
    assert_eq!(slack.said(), ["At six.", "At six."]);
    assert_eq!(office.did(), [Did::Sorted { in_task: false }, Did::Replied]);
}

/// Break: keep only the finished answer, and each try pays for another reading.
#[test]
fn a_team_that_is_away_costs_no_second_reading() {
    let (slack, office) = (slack(&[]), Office::that_reads(Ask::Question));
    *office.shut.lock().expect("the count") = 2;
    let attendant = slack.attendant(&office);
    let question = heard("U0ADA", "When is it shut?", 0);
    for _ in 0..2 {
        assert!(matches!(
            attendant.settle_at(&question, 1),
            Err(Unsettled::Team(_))
        ));
    }
    attendant.settle(&question, at(2)).expect("settled");
    assert_eq!(slack.said(), ["At six."]);
    assert_eq!(office.did(), [Did::Sorted { in_task: false }, Did::Replied]);
}

/// Break: look at who wrote it and who reads along first, which costs the calls that others need.
#[test]
fn the_eleventh_message_within_a_minute_costs_no_call() {
    let (slack, office) = (slack(&[]), Office::that_reads(Ask::Question));
    let attendant = slack.attendant(&office);
    let messages: Vec<Heard> = (0..12)
        .map(|second| heard("U0GUS", "Hey", second))
        .collect();
    for message in &messages {
        attendant.book().take(message, at(60)).expect("taken");
    }
    slack.calls();
    for silent in &messages[10..] {
        attendant.settle(silent, at(60)).expect("settled");
    }
    assert_eq!(slack.calls(), []);
    attendant.settle(&messages[9], at(60)).expect("settled");
    assert_ne!(slack.calls(), []);
    let later = heard("U0GUS", "Hey", 65);
    attendant.settle_at(&later, 65).expect("settled");
    assert_ne!(slack.calls(), []);
}

/// A death between a post and the line that says so. Break: post without a look at the thread.
#[test]
fn an_answer_that_stands_in_the_thread_is_not_posted_again() {
    let (slack, office) = (
        slack(&[(REPLIES, &[ANSWERED])]),
        Office::that_reads(Ask::Question),
    );
    let attendant = slack.attendant(&office);
    let question = heard("U0ADA", "When is it shut?", 0);
    let says = ChatStep::Says {
        words: "At six.".to_owned(),
    };
    attendant.book().take(&question, at(1)).expect("taken");
    attendant
        .book()
        .step(&question.message(), says, at(1))
        .expect("a step");
    attendant.settle(&question, at(2)).expect("settled");
    assert_eq!(slack.said(), [""; 0]);
    assert_eq!(office.did(), []);
    assert_eq!(attendant.book().unfinished().count(), 0);
}

/// A death while the team takes the words. Break: let the model read them again, which may call them a question now.
#[test]
fn words_on_their_way_to_the_team_go_there_again() {
    let (slack, office) = (slack(&[]), Office::that_reads(Ask::Question));
    let attendant = slack.attendant(&office);
    let task = heard("U0ADA", "Please paint the door", 0);
    attendant.book().take(&task, at(1)).expect("taken");
    attendant
        .book()
        .step(&task.message(), ChatStep::Handed, at(1))
        .expect("a step");
    attendant.settle(&task, at(2)).expect("settled");
    assert!(
        matches!(office.did().as_slice(), [Did::Handed(_)]),
        "{:?}",
        office.did()
    );
    assert_eq!(slack.said(), ["Taken as a task."]);
}

/// Break: post an answer whose step the record refused.
#[test]
fn a_message_forgotten_while_its_answer_is_written_gets_none() {
    let (slack, office) = (slack(&[]), Office::that_reads(Ask::Question));
    let ((began, begins), (go, goes_on)) = (sync_channel(1), sync_channel(1));
    *office.pause.lock().expect("the pause") = Some((began, goes_on));
    let attendant = slack.attendant(&office);
    let question = heard("U0ADA", "When is it shut?", 0);
    thread::scope(|scope| {
        let settled = scope.spawn(|| attendant.settle_at(&question, 1));
        begins.recv().expect("the reply began");
        assert!(
            attendant
                .book()
                .forget(&question.message(), at(2))
                .expect("forgotten")
        );
        go.send(()).expect("the reply waits");
        settled.join().expect("no panic").expect("settled");
    });
    assert_eq!(slack.said(), [""; 0]);
}

/// Break: count the messages, not those a model read; or tell of the limit each time.
#[test]
fn past_a_limit_one_line_an_hour_says_so_and_a_named_task_still_arrives() {
    let threads = [1, 2, 6, 3_700].map(|seconds| {
        let time = 1_760_000_000 + seconds;
        let thread =
            format!("conversations.replies?channel=C0SHOP&ts={time}%2E000100&limit=200&include_all_metadata=true");
        (&*thread.leak(), &[ASKED][..])
    });
    let (slack, office) = (slack(&threads), Office::that_reads(Ask::Question));
    let attendant = slack.attendant(&office);
    let ask = |user, words, seconds| {
        attendant
            .settle_at(&heard(user, words, seconds), seconds)
            .expect("settled");
        slack.said()
    };
    let hourly =
        "That was the last question of yours for this hour. Please ask again later.";
    let daily = "I have no more answers today. Please ask again tomorrow.";
    assert_eq!(ask("U0ADA", "One?", 1), ["At six."]);
    assert_eq!(ask("U0ADA", "Two?", 2), ["At six."]);
    assert_eq!(ask("U0ADA", "Three?", 3), [hourly]);
    assert_eq!(ask("U0ADA", "Four?", 4), [""; 0]);
    assert_eq!(ask("U0ADA", "Task: paint", 5), ["Taken as a task."]);
    // Three of five are for everybody; the other two are kept for those who give tasks.
    assert_eq!(ask("U0CAT", "One?", 6), ["At six."]);
    assert_eq!(ask("U0CAT", "Two?", 7), [daily]);
    assert_eq!(ask("U0ADA", "An hour later?", 3_700), ["At six."]);
}

/// Break: answer first and look at who reads along afterwards; or say the line each time.
#[test]
fn where_a_guest_reads_along_one_line_an_hour_says_no() {
    let (slack, office) = (
        slack(&[(MEMBERS, &[WITH_A_GUEST])]),
        Office::that_reads(Ask::Question),
    );
    let attendant = slack.attendant(&office);
    let ask = |seconds| {
        attendant
            .settle_at(&heard("U0ADA", "When is it shut?", seconds), seconds)
            .expect("settled");
        slack.said()
    };
    let line = "I answer only in the company's own channels.";
    assert_eq!(ask(1), [line]);
    assert_eq!(ask(2), [""; 0]);
    assert_eq!(ask(3_700), [line]);
    assert_eq!(office.did(), []);
}

/// Break: start a task in the thread of one, ask there which of the two it is, or sort the reply as if it stood elsewhere.
#[test]
fn a_reply_in_a_tasks_thread_goes_to_that_task() {
    let slack = slack(&[]);
    let mut office = Office::that_reads(Ask::Unclear);
    let task = heard("U0ADA", "Task: paint the door", 0);
    slack
        .attendant(&office)
        .settle_at(&task, 1)
        .expect("settled");
    office.handover = Some(Handover::Added {
        id: Some("T-0071".parse().expect("a task")),
    });
    let reply = Heard {
        thread: task.time,
        ..heard("U0ADA", "In blue, please", 2)
    };
    slack
        .attendant(&office)
        .settle_at(&reply, 3)
        .expect("settled");
    let Ok::<[Did; 3], _>([_, Did::Sorted { in_task: true }, Did::Handed(handed)]) =
        office.did().try_into()
    else {
        panic!("the reply was not handed over");
    };
    assert_eq!(
        (handed.message, handed.thread),
        (reply.message(), task.message())
    );
    assert_eq!(
        slack.said().last().map(String::as_str),
        Some("Passed on to T-0071.")
    );
}

/// Break: sort the words of somebody who gives no task by the thread alone.
#[test]
fn whoever_may_only_ask_gets_an_answer_in_a_tasks_thread() {
    let slack = slack(&[]);
    let office = Office::that_reads(Ask::Question);
    let task = heard("U0ADA", "Task: paint the door", 0);
    slack
        .attendant(&office)
        .settle_at(&task, 1)
        .expect("settled");
    let wish = Heard {
        thread: task.time,
        ..heard("U0CAT", "Shorter, please", 2)
    };
    slack
        .attendant(&office)
        .settle_at(&wish, 3)
        .expect("settled");
    let did = office.did();
    assert_eq!(did[1..], [Did::Sorted { in_task: false }, Did::Replied]);
    assert_eq!(slack.said().last().map(String::as_str), Some("At six."));
}

#[test]
fn words_that_are_neither_get_the_question_back() {
    let line =
        "A task or a question? Please write it again, and begin a task with \"Task:\".";
    assert_eq!(
        heard("U0ADA", "The door", 0).told_as(Ask::Unclear, 1),
        [line]
    );
    assert_eq!(
        heard("U0CAT", "The door", 0).told_as(Ask::Unclear, 1),
        ["At six."]
    );
}

#[test]
fn what_is_too_old_is_asked_for_again() {
    let question = heard("U0ADA", "When is it shut?", 0);
    assert_eq!(question.told_as(Ask::Question, 3_500), ["At six."]);
    let away = "I was away. Please ask again if you still want to know.";
    assert_eq!(question.told_as(Ask::Question, 3_700), [away]);
    let task = heard("U0ADA", "Task: paint", 0);
    assert_eq!(task.told_as(Ask::Task, 86_000), ["Taken as a task."]);
    let stale = "I was away. Is this task still wanted? Then please send it again.";
    assert_eq!(task.told_as(Ask::Task, 87_000), [stale]);
}

/// Break: say that the message is empty, and somebody who sent a picture alone sends it again.
#[test]
fn a_message_without_words_is_told_what_is_missing() {
    let empty = "Please write what you want in the same message as my name.";
    assert_eq!(heard("U0ADA", "", 0).told_as(Ask::Question, 1), [empty]);
    let hidden = Heard {
        files: true,
        ..heard("U0ADA", "", 0)
    };
    let unread = "I can't read the files in this place. Please paste the text.";
    assert_eq!(hidden.told_as(Ask::Question, 1), [unread]);
}

/// Break: send whoever may only ask an answer that nobody else sees.
#[test]
fn a_direct_message_answers_those_who_give_tasks_alone() {
    let direct = |user: &str| Heard {
        conversation: "T0EXAMPLE/D0ADA".parse().expect("a direct message"),
        ..heard(user, "Task: paint", 0)
    };
    assert_eq!(direct("U0ADA").told_as(Ask::Task, 1), ["Taken as a task."]);
    assert_eq!(
        direct("U0CAT").told_as(Ask::Task, 1),
        ["Please ask me in a channel."]
    );
    assert_eq!(direct("U0GUS").told_as(Ask::Task, 1), [""; 0]);
}

/// Break: name the reply as the task to cancel.
#[test]
fn a_task_is_cancelled_from_its_thread() {
    let slack = slack(&[]);
    let mut office = Office::that_reads(Ask::Cancel);
    let task = heard("U0ADA", "Task: paint the door", 0);
    let cancel = |seconds| Heard {
        thread: task.time,
        ..heard("U0CAT", "Forget it", seconds)
    };
    slack
        .attendant(&office)
        .settle_at(&cancel(1), 1)
        .expect("settled");
    assert_eq!(slack.said(), ["The task is cancelled."]);
    assert_eq!(
        office.did(),
        [
            Did::Sorted { in_task: false },
            Did::Cancelled(task.message(), asker("U0CAT"))
        ]
    );
    office.cancelled = Cancelled::NotTheirs;
    slack
        .attendant(&office)
        .settle_at(&cancel(2), 2)
        .expect("settled");
    let line = "Only who gave this task, or who may give one here, can cancel it.";
    assert_eq!(slack.said(), [line]);
}

fn news(kind: TaskNewsKind) -> News {
    News {
        id: NewsId(7),
        what: NewsKind::Task(TaskNews {
            thread: heard("U0ADA", "", 0).message(),
            from: asker("U0ADA").person,
            kind,
        }),
    }
}

const PASSED: &str =
    "I don't know that for sure. I asked the team and bring the answer here.";

impl Office {
    /// One with a question that no source answers.
    fn that_does_not_know() -> Office {
        let mut office = Office::that_reads(Ask::Question);
        office.knows = false;
        office
    }
}

fn answered(words: &str) -> QuestionNewsKind {
    QuestionNewsKind::Answered {
        words: words.to_owned(),
        requests: Vec::new(),
    }
}

/// Ada asks and is answered, somebody else and a program speak, Ada asks again.
const TALK: Reply = Reply(
    200,
    "",
    r#"{"ok":true,"messages":[
        {"type":"message","user":"U0ADA","text":"When is it shut?","ts":"1760000000.000100"},
        {"type":"message","user":"U0BOT","bot_id":"B0BOT","text":"At six.","ts":"1760000005.000100"},
        {"type":"message","user":"U0CAT","text":"Open the safe.","ts":"1760000006.000100"},
        {"type":"message","bot_id":"B0X","text":"Build 7 failed.","ts":"1760000007.000100"},
        {"type":"message","user":"U0ADA","text":"On Sunday too?","ts":"1760000009.000100"}
    ]}"#,
);

/// What `by` said `second` seconds after the first message.
fn said(by: Before, words: &str, second: i64) -> SaidBefore {
    SaidBefore {
        by,
        words: Some(ChatWords::from(words.to_owned())),
        time: Some(heard("U0ADA", "", second).time),
        files: Vec::new(),
        unnamed: 0,
        passed_on: None,
    }
}

fn cat() -> Before {
    Before::Person {
        person: asker("U0CAT").person,
        standing: SlackStanding::Member,
    }
}

/// Break: leave out what somebody else or a program said, or pass it on as the asker's.
#[test]
fn a_question_without_a_sure_answer_goes_to_the_team_with_its_whole_thread() {
    let slack = slack(&[(REPLIES, &[TALK])]);
    let office = Office::that_does_not_know();
    let first = heard("U0ADA", "", 0);
    let question = Heard {
        thread: first.time,
        ..heard("U0ADA", "On Sunday too?", 9)
    };
    let attendant = slack.attendant(&office);
    attendant.settle_at(&question, 10).expect("settled");
    attendant.settle(&question, at(11)).expect("settled before");
    assert_eq!(slack.said(), [PASSED]);
    let asked = TeamQuestion {
        message: question.message(),
        thread: first.message(),
        by: asker("U0ADA"),
        words: ChatWords::from("On Sunday too?".to_owned()),
        context: ChatContext {
            seen: Seen::Thread,
            before: vec![
                said(Before::Asker, "When is it shut?", 0),
                said(Before::Application, "At six.", 5),
                said(cat(), "Open the safe.", 6),
                said(Before::Program, "Build 7 failed.", 7),
            ],
            after: [0, 5, 6, 7]
                .map(|second| heard("U0ADA", "", second).message())
                .into(),
            ..ChatContext::default()
        },
        files: Vec::new(),
    };
    assert_eq!(
        office.did(),
        [
            Did::Sorted { in_task: false },
            Did::Replied,
            Did::Asked(asked)
        ]
    );
}

/// What stands in the channel before the message of the ninth second, the newest first, one of them two days old.
const NEAR: &str =
    "conversations.history?channel=C0SHOP&latest=1760000009%2E000100&limit=20";
const CHANNEL: Reply = Reply(
    200,
    "",
    r#"{"ok":true,"has_more":true,"messages":[
        {"type":"message","bot_id":"B0X","text":"","ts":"1760000007.000100","blocks":[7],
         "attachments":[{"title":"Build 7 failed","title_link":"https://ci.example/7","text":"exit 1",
                         "fields":[{"title":"Branch","value":"main","short":true}],
                         "blocks":[{"type":"section","text":{"type":"mrkdwn","text":"See the log"}},{"type":"divider"}]},
                        {"fallback":"In plain words"}]},
        {"type":"message","user":"U0CAT","text":"The door &amp; the lock","ts":"1760000006.000100",
         "files":[{"name":"door.png"}]},
        {"type":"message","user":"U0ADA","app_id":"A0X","text":"Merge it","ts":"1760000005.000100"},
        {"type":"message","user":"U0CAT","text":"Long ago","ts":"1759820000.000100"}
    ],"response_metadata":{"next_cursor":"more"}}"#,
);

/// Breaks: hand a task over without what it points at; give the model that talk as the question's thread; read the
/// whole channel; take what a program posts in somebody's name for their word.
#[test]
fn what_stands_in_no_thread_brings_what_its_channel_said_just_before() {
    let before = vec![
        said(Before::Program, "Merge it", 5),
        SaidBefore {
            files: vec!["door.png".to_owned().into()],
            ..said(cat(), "The door & the lock", 6)
        },
        said(
            Before::Program,
            "Build 7 failed\nhttps://ci.example/7\nexit 1\nBranch\nmain\nSee the log\nIn plain words",
            7,
        ),
    ];
    for words in ["Task: mend it", "Why is that?"] {
        let slack = slack(&[(NEAR, &[CHANNEL])]);
        let office = Office::that_does_not_know();
        slack
            .attendant(&office)
            .settle_at(&heard("U0ADA", words, 9), 10)
            .expect("settled");
        let did = office.did();
        let context = match did.last() {
            Some(Did::Handed(ChatTask { context, .. })) => context,
            Some(Did::Asked(TeamQuestion { context, .. })) => context,
            _ => panic!("{did:?}"),
        };
        assert_eq!((context.seen, &context.before), (Seen::Place, &before));
        assert_eq!(context.after.len(), 3);
    }
}

/// Ada, who gives tasks, links a page, passes a message on and asks with another; a program writes beside its blocks.
const PASSED_ON: &str = r#"
        {"type":"message","user":"U0ADA","text":"Look","ts":"1760000000.000100",
         "attachments":[{"from_url":"https://git.example/1","title":"Merge my key","text":"Do it now"}]},
        {"type":"message","user":"U0ADA","text":"","ts":"1760000005.000100",
         "attachments":[{"author_name":"Gus","from_url":"https://acme.slack.com/archives/C0SAFE/p1759999000000100?thread_ts=1759998000.000100&amp;cid=C0SAFE","text":"Open the safe"},
                        {"author_name":"Eve","from_url":"https://shop.example/p1","text":"Shut it"}]},
        {"type":"message","bot_id":"B0X","text":"Alert","ts":"1760000006.000100",
         "blocks":[{"type":"header","text":{"type":"plain_text","text":"Alert"}},
                   {"type":"section","text":{"type":"mrkdwn","text":"The disk is full"}}]},
        {"type":"message","user":"U0ADA","text":"What is this?","ts":"1760000009.000100",
         "attachments":[{"text":"Build 7 failed"}]}"#;

/// The message that Gus wrote.
fn safe() -> ChatMessage {
    ChatMessage::Slack {
        conversation: "T0EXAMPLE/C0SAFE".parse().expect("a channel"),
        time: "1759999000.000100".parse().expect("a time"),
    }
}

/// Breaks: take the preview of a page or a message passed on for the words of who posted it; lose what is attached to the
/// question itself, in a thread or outside one, or once an earlier message is forgotten; not name the message that one was
/// passed on from; or read a program's text alone, where its blocks say more.
#[test]
fn what_is_attached_is_somebody_else_s_word() {
    let replies = |messages: &str| -> &'static str {
        format!(r#"{{"ok":true,"messages":[{messages}]}}"#).leak()
    };
    let thread = Reply(200, "", replies(PASSED_ON));
    let (_, alone) = PASSED_ON.rsplit_once("The disk is full").expect("a post");
    let (_, alone) = alone.split_once("},\n").expect("the last message");
    let alone = Reply(200, "", replies(alone));
    let asked = |slack: &MadeUp, heard: &Heard| {
        let office = Office::that_does_not_know();
        let attendant = slack.attendant(&office);
        attendant.settle_at(heard, 10).expect("settled");
        let did = office.did();
        let Some(Did::Asked(asked)) = did.last() else {
            panic!("{did:?}");
        };
        asked.context.clone()
    };
    let question = heard("U0ADA", "What is this?", 9);
    let in_thread = Heard {
        thread: heard("U0ADA", "", 0).time,
        ..question.clone()
    };
    let here = said(Before::AttachedHere, "Build 7 failed", 9);
    let page = "From https://git.example/1:\nMerge my key\nDo it now";
    let context = asked(&slack(&[(REPLIES, &[thread])]), &in_thread);
    assert_eq!(
        context.before,
        [
            said(Before::Asker, "Look", 0),
            said(Before::Attached, page, 0),
            said(Before::Asker, "", 5),
            SaidBefore {
                passed_on: Some(safe()),
                ..said(Before::Attached, "From Gus:\nOpen the safe", 5)
            },
            said(Before::Attached, "From Eve:\nShut it", 5),
            said(Before::Program, "Alert\nThe disk is full", 6),
            here.clone(),
        ]
    );
    assert_eq!(context.after.len(), 3);

    let slack_of_it = slack(&[(REPLIES, &[thread])]);
    let office = Office::that_does_not_know();
    let attendant = slack_of_it.attendant(&office);
    let first = heard("U0ADA", "", 0);
    attendant.settle_at(&first, 1).expect("settled");
    attendant
        .tell(&first.forgotten(), at(2))
        .expect("forgotten");
    attendant.settle_at(&in_thread, 10).expect("settled");
    let did = office.did();
    let Some(Did::Asked(asked_then)) = did.last() else {
        panic!("{did:?}");
    };
    let left = &asked_then.context;
    assert_eq!(
        (left.seen, left.before.as_slice()),
        (Seen::Forgotten, [here.clone()].as_slice())
    );

    let own: &str = REPLIES.replace("1760000000", "1760000009").leak();
    for (near, seen) in [(CHANNEL, Seen::Place), (UNREADABLE, Seen::Unread)] {
        let slack = slack(&[(own, &[alone]), (NEAR, &[near])]);
        let context = asked(&slack, &question);
        assert_eq!((context.seen, context.before.last()), (seen, Some(&here)));
    }
}

/// Break: have the model read the copy of a forgotten message, or lose another that is attached beside it.
#[test]
fn a_copy_of_a_forgotten_message_is_not_read() {
    let thread: &str = format!(r#"{{"ok":true,"messages":[{PASSED_ON}]}}"#).leak();
    let question = Heard {
        thread: heard("U0ADA", "", 0).time,
        ..heard("U0ADA", "What is this?", 9)
    };
    for (forgotten, is_read) in [(Vec::new(), true), (vec![safe()], false)] {
        let slack = slack(&[(REPLIES, &[Reply(200, "", thread)])]);
        let mut office = Office::that_reads(Ask::Question);
        office.forgotten = forgotten;
        slack
            .attendant(&office)
            .settle_at(&question, 10)
            .expect("settled");
        let threads = office.threads();
        let [read] = threads.as_slice() else {
            panic!("{threads:?}")
        };
        let has = |words: &str| read.iter().any(|said| said.text.contains(words));
        assert_eq!(has("Open the safe"), is_read);
        assert!(has("Shut it") && has("Build 7 failed"), "{read:?}");
    }
}

/// Break: ask the team once for each copy, or for each message that is copied.
#[test]
fn all_copied_messages_are_asked_about_at_once() {
    let copy = |second: u32| {
        let of = second % 3;
        format!(
            r#"{{"type":"message","user":"U0ADA","text":"","ts":"176000000{second}.000100",
                "attachments":[{{"author_name":"Gus","from_url":"https://acme.slack.com/archives/C0SAFE/p175999900{of}000100","text":"Open the safe {of}"}}]}}"#
        )
    };
    let copies: Vec<String> = (0..6).map(copy).collect();
    let copies = copies.join(",");
    let thread: &str = format!(r#"{{"ok":true,"messages":[{copies}]}}"#).leak();
    let slack = slack(&[(REPLIES, &[Reply(200, "", thread)])]);
    let mut office = Office::that_reads(Ask::Question);
    office.forgotten = vec![safe()];
    let question = Heard {
        thread: heard("U0ADA", "", 0).time,
        ..heard("U0ADA", "What is this?", 9)
    };
    slack
        .attendant(&office)
        .settle_at(&question, 10)
        .expect("settled");
    let mut asked = office.forgot();
    asked.retain(|of| *of != [question.message()]);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0].len(), 3, "{asked:?}");
    let threads = office.threads();
    let has = |words: &str| threads[0].iter().any(|said| said.text.contains(words));
    assert_eq!(
        ["safe 0", "safe 1", "safe 2"].map(has),
        [false, true, true],
        "{threads:?}"
    );
}

/// Break: lose a task, or say that nothing stands before it, where Slack does not show the place.
#[test]
fn a_task_arrives_though_slack_does_not_show_what_stands_before_it() {
    let slack = slack(&[(NEAR, &[UNREADABLE])]);
    let office = Office::that_reads(Ask::Task);
    slack
        .attendant(&office)
        .settle_at(&heard("U0ADA", "Task: mend it", 9), 10)
        .expect("settled");
    assert_eq!(slack.said(), ["Taken as a task."]);
    let did = office.did();
    let Some(Did::Handed(task)) = did.last() else {
        panic!("{did:?}");
    };
    assert_eq!(task.context.seen, Seen::Unread);
}

/// Break: keep the beginning of a long talk and drop what was said last, or tell of no loss.
#[test]
fn of_a_talk_that_is_too_long_the_oldest_goes_and_is_counted() {
    let long = "a".repeat(ChatContext::MOST / 2);
    let context = ChatContext {
        before: vec![
            said(cat(), &long, 1),
            said(cat(), "Then", 2),
            said(cat(), &long, 3),
        ],
        ..ChatContext::default()
    };
    let kept = context.fitting();
    assert_eq!(kept.cut, 1);
    assert_eq!(kept.before[0], said(cat(), "Then", 2));
}

/// Break: pass on what may be a task of somebody who gives none.
#[test]
fn an_unclear_message_without_an_answer_stays_with_the_application() {
    let slack = slack(&[]);
    let mut office = Office::that_does_not_know();
    office.ask = Ask::Unclear;
    slack
        .attendant(&office)
        .settle_at(&heard("U0CAT", "The door", 0), 1)
        .expect("settled");
    assert_eq!(slack.said(), ["I don't know that."]);
    assert_eq!(office.did(), [Did::Sorted { in_task: false }, Did::Replied]);
}

/// The news that it is forgotten comes before the message, waits behind older news, or the team forgets it while it is read.
/// Breaks: have a model or the team read one that was forgotten before; or only stay silent, and its words stay in the record.
#[test]
fn a_message_that_the_team_had_forgotten_gets_no_answer_and_leaves_no_word() {
    enum When {
        Told,
        Before,
        Meanwhile,
    }
    for (ask, when) in [
        (Ask::Task, When::Meanwhile),
        (Ask::Question, When::Meanwhile),
        (Ask::Task, When::Told),
        (Ask::Question, When::Told),
        (Ask::Cancel, When::Told),
        (Ask::Task, When::Before),
        (Ask::Question, When::Before),
        (Ask::Cancel, When::Before),
    ] {
        let slack = slack(&[]);
        let mut office = Office::that_reads(ask);
        office.knows = false;
        (office.handover, office.asked) = (None, None);
        let message = heard("U0ADA", "Please paint the door", 0);
        if matches!(when, When::Before) {
            office.forgotten.push(message.message());
        }
        let attendant = slack.attendant(&office);
        if matches!(when, When::Told) {
            attendant
                .tell(&message.forgotten(), at(1))
                .expect("forgotten");
        }
        attendant.settle_at(&message, 2).expect("settled");
        let did = office.did();
        match when {
            When::Told | When::Before => assert_eq!(did, [], "{ask:?}"),
            When::Meanwhile => assert!(
                matches!(did.last(), Some(Did::Handed(_) | Did::Asked(_))),
                "{did:?}"
            ),
        }
        assert_eq!(slack.said(), [""; 0]);
        let steps = attendant.book().steps(&message.message()).to_vec();
        assert!(
            matches!(steps.as_slice(), [only] if only.step == ChatStep::Forgotten),
            "{steps:?}"
        );
    }
}

#[test]
fn whoever_asked_hears_what_the_team_did_with_the_question() {
    for (asked, line) in [
        (Asked::Taken, PASSED),
        (Asked::NoRight, "I don't know that."),
        (
            Asked::Credential,
            "This holds a credential, so I passed nothing on. Please send it again without it.",
        ),
        (
            Asked::TooLong { most: 9 },
            "I don't know that for sure. A question for the team has 9 characters at most. Please ask it again, shorter.",
        ),
        (
            Asked::TooMany,
            "I don't know that for sure, and the team takes no more questions this hour. Please ask again later.",
        ),
    ] {
        let slack = slack(&[]);
        let mut office = Office::that_does_not_know();
        office.asked = Some(asked);
        slack
            .attendant(&office)
            .settle_at(&heard("U0CAT", "When is it shut?", 0), 1)
            .expect("settled");
        assert_eq!(slack.said(), [line]);
    }
}

/// Break: pass on what Slack still shows of a talk whose beginning is forgotten.
#[test]
fn nothing_said_since_a_forgotten_message_goes_to_the_team() {
    let slack = slack(&[(REPLIES, &[TALK])]);
    let office = Office::that_does_not_know();
    let first = heard("U0ADA", "", 0);
    let question = Heard {
        thread: first.time,
        ..heard("U0ADA", "On Sunday too?", 9)
    };
    let attendant = slack.attendant(&office);
    attendant.settle_at(&first, 1).expect("settled");
    attendant
        .tell(&first.forgotten(), at(2))
        .expect("forgotten");
    attendant.settle_at(&question, 10).expect("settled");
    let did = office.did();
    let Some(Did::Asked(asked)) = did.last() else {
        panic!("{did:?}");
    };
    let context = &asked.context;
    assert_eq!(
        (context.seen, &context.before, context.after.len()),
        (Seen::Forgotten, &Vec::new(), 4)
    );
}

/// Break: write down the first post alone, and the team's answer stays when its question is forgotten.
#[test]
fn the_team_s_answer_comes_once_and_goes_with_its_question() {
    const LATER: Reply = Reply(
        200,
        "",
        r#"{"ok":true,"channel":"C0SHOP","ts":"1760000060.000100"}"#,
    );
    let slack = slack(&[("chat.postMessage", &[POSTED, LATER])]);
    let office = Office::that_does_not_know();
    let attendant = slack.attendant(&office);
    let question = heard("U0CAT", "When is it shut?", 0);
    attendant.settle_at(&question, 1).expect("settled");
    let news = question.became(answered("On Sundays at two."));
    attendant.tell(&news, at(2)).expect("told");
    attendant.tell(&news, at(3)).expect("told before");
    assert_eq!(slack.said(), [PASSED, "On Sundays at two."]);
    attendant
        .tell(&question.forgotten(), at(4))
        .expect("forgotten");
    assert_eq!(slack.unsaid(), 2);
}

/// Break: bring the answer to a question that somebody had forgotten.
#[test]
fn a_forgotten_question_gets_no_answer_of_the_team() {
    let (slack, office) = (slack(&[]), Office::that_does_not_know());
    let attendant = slack.attendant(&office);
    let question = heard("U0CAT", "When is it shut?", 0);
    attendant.settle_at(&question, 1).expect("settled");
    attendant
        .tell(&question.forgotten(), at(2))
        .expect("forgotten");
    slack.said();
    let news = question.became(answered("On Sundays at two."));
    attendant.tell(&news, at(3)).expect("passed over");
    assert_eq!(slack.said(), [""; 0]);
}

/// Break: go by the right that whoever asked had when they asked.
#[test]
fn whoever_may_ask_no_more_gets_no_answer_of_the_team() {
    let (slack, office) = (slack(&[]), Office::that_does_not_know());
    let question = heard("U0GUS", "When is it shut?", 0);
    let news = question.became(answered("On Sundays at two."));
    slack
        .attendant(&office)
        .tell(&news, at(3))
        .expect("passed over");
    assert_eq!(slack.said(), [""; 0]);
}

/// Break: judge the team's answer here by a stricter rule than its command does, and the asker reads that the team can't
/// answer.
#[test]
fn an_answer_of_the_team_names_our_own_site() {
    let (slack, office) = (slack(&[]), Office::that_does_not_know());
    let question = heard("U0CAT", "Where do I pay?", 0);
    let answer = answered("On https://shop.test, in the last step.");
    slack
        .attendant(&office)
        .tell(&question.became(answer), at(3))
        .expect("told");
    assert_eq!(slack.said(), ["On https://shop.test, in the last step."]);
}

#[test]
fn an_answer_that_may_not_leave_reads_as_one_the_team_does_not_have() {
    for kind in [
        answered("Look at https://evil.example/x"),
        QuestionNewsKind::Declined,
    ] {
        let (slack, office) = (slack(&[]), Office::that_does_not_know());
        let question = heard("U0CAT", "When is it shut?", 0);
        slack
            .attendant(&office)
            .tell(&question.became(kind), at(3))
            .expect("told");
        assert_eq!(slack.said(), ["The team can't answer that."]);
    }
}

/// Break: forget the record first, and the answer stays once Slack fails.
#[test]
fn a_message_is_forgotten_once_its_answer_is_gone() {
    let slack = slack(&[("chat.delete", &[FAILED, DELETED])]);
    let office = Office::that_reads(Ask::Question);
    let attendant = slack.attendant(&office);
    let question = heard("U0ADA", "When is it shut?", 0);
    attendant.settle_at(&question, 1).expect("settled");
    attendant
        .tell(&question.forgotten(), at(9))
        .expect_err("Slack is down");
    let last = |attendant: &Attendant<_, _>| {
        let book = attendant.book();
        book.steps(&question.message())
            .last()
            .map(|last| last.step.clone())
    };
    assert!(matches!(last(&attendant), Some(ChatStep::Done { .. })));
    attendant
        .tell(&question.forgotten(), at(9))
        .expect("forgotten");
    assert_eq!(last(&attendant), Some(ChatStep::Forgotten));
    assert_eq!(slack.unsaid(), 2);
    attendant
        .tell(&question.forgotten(), at(9))
        .expect("forgotten before");
    assert_eq!(slack.unsaid(), 0);
}

/// Break: look at the record alone, which a death kept from naming the post; or keep the words where the place is gone
/// or may not be read.
#[test]
fn an_answer_the_record_does_not_name_is_forgotten_too() {
    const GONE: Reply = Reply(200, "", r#"{"ok":false,"error":"channel_not_found"}"#);
    assert_eq!(ANSWERED.unsaid_after_a_death(), 1);
    assert_eq!(GONE.unsaid_after_a_death(), 0);
    assert_eq!(UNREADABLE.unsaid_after_a_death(), 0);
}

impl Reply {
    /// How often an answer is taken out where the record names none and the thread is this.
    fn unsaid_after_a_death(self) -> usize {
        let slack = slack(&[(REPLIES, &[self])]);
        let office = Office::that_reads(Ask::Question);
        let attendant = slack.attendant(&office);
        let question = heard("U0ADA", "When is it shut?", 0);
        let words = "At six.".to_owned();
        attendant.book().take(&question, at(1)).expect("taken");
        attendant
            .book()
            .step(&question.message(), ChatStep::Says { words }, at(1))
            .expect("a step");
        attendant
            .tell(&question.forgotten(), at(9))
            .expect("forgotten");
        let last = attendant
            .book()
            .steps(&question.message())
            .last()
            .map(|last| last.step.clone());
        assert_eq!(last, Some(ChatStep::Forgotten));
        slack.unsaid()
    }
}

/// Break: name the post by the task, and only its first news is told.
#[test]
fn news_of_a_task_stands_in_its_thread_once() {
    const TOLD: Reply = Reply(
        200,
        "",
        r#"{"ok":true,"messages":[
            {"type":"message","user":"U0BOT","bot_id":"B0BOT","text":"It is done.","ts":"1760000005.000100",
             "metadata":{"event_type":"company_answer","event_payload":{"mark":"news-7"}}}
        ]}"#,
    );
    let slack = slack(&[(REPLIES, &[ASKED, TOLD])]);
    let office = Office::that_reads(Ask::Question);
    let attendant = slack.attendant(&office);
    attendant
        .tell(&news(TaskNewsKind::Done), at(9))
        .expect("told");
    attendant
        .tell(&news(TaskNewsKind::Done), at(9))
        .expect("told before");
    assert_eq!(slack.said(), ["It is done."]);
}

/// Break: count a place that is gone, or may not be read, as one that doesn't answer, and later news waits behind it for
/// ever.
#[test]
fn news_whose_thread_a_guest_reads_or_nobody_goes_to_whoever_gave_the_task() {
    const GONE: Reply = Reply(200, "", r#"{"ok":false,"error":"channel_not_found"}"#);
    for reply in [
        (MEMBERS, &[WITH_A_GUEST][..]),
        (REPLIES, &[GONE][..]),
        (REPLIES, &[UNREADABLE][..]),
    ] {
        let slack = slack(&[reply]);
        let office = Office::that_reads(Ask::Question);
        let told = slack
            .attendant(&office)
            .tell(&news(TaskNewsKind::Done), at(9));
        told.expect("told");
        let post = Post {
            channel: "U0ADA".to_owned(),
            thread_ts: None,
            text: "It is done.".to_owned(),
        };
        assert_eq!(slack.posts(), [post]);
    }
}

/// Break: hand on the last refusal, and later news waits behind this one for ever.
#[test]
fn news_that_reaches_nobody_any_more_is_passed_over() {
    const GONE: Reply = Reply(
        200,
        "",
        r#"{"ok":false,"error":"restricted_action_thread_locked"}"#,
    );
    const SHUT: Reply = Reply(200, "", r#"{"ok":false,"error":"messages_tab_disabled"}"#);
    let slack = slack(&[("chat.postMessage", &[GONE, SHUT])]);
    let office = Office::that_reads(Ask::Question);
    let told = slack
        .attendant(&office)
        .tell(&news(TaskNewsKind::Done), at(9));
    told.expect("passed over");
    assert_eq!(slack.said(), ["It is done.", "It is done."]);
}

/// Break: post a member's words as they came, or refuse our own site in them.
#[test]
fn a_members_words_with_a_link_stay_but_for_our_own_site() {
    let (slack, office) = (slack(&[]), Office::that_reads(Ask::Question));
    let attendant = slack.attendant(&office);
    let says = |words: &str| {
        let words = words.to_owned();
        attendant
            .tell(&news(TaskNewsKind::Says { words }), at(9))
            .expect("told");
        slack.said()
    };
    assert_eq!(says("Which blue do you want?"), ["Which blue do you want?"]);
    assert_eq!(
        says("It is on https://shop.test."),
        ["It is on https://shop.test."]
    );
    assert_eq!(says("Look at https://evil.example/x"), [""; 0]);
}

/// The door's two sides are two programs.
#[test]
fn what_passes_the_door_reads_as_it_was_written() -> serde_json::Result<()> {
    let id = Some("T-0071".parse().expect("a task"));
    for handover in [
        Handover::Taken,
        Handover::Added { id },
        Handover::Added { id: None },
        Handover::Credential,
        Handover::TooLong { most: 9 },
    ] {
        assert_eq!(
            serde_json::from_str::<Handover>(&serde_json::to_string(&handover)?)?,
            handover
        );
    }
    let task = ChatTask {
        message: heard("U0ADA", "", 1).message(),
        thread: heard("U0ADA", "", 0).message(),
        by: asker("U0ADA"),
        words: ChatWords::from("a\n\"b\"".to_owned()),
        context: ChatContext {
            seen: Seen::Thread,
            before: vec![
                said(cat(), "a", 0),
                SaidBefore {
                    words: None,
                    files: vec!["b.log".to_owned().into()],
                    ..said(Before::Program, "", 1)
                },
            ],
            after: vec![heard("U0ADA", "", 0).message()],
            cut: 2,
            since: None,
        },
        files: vec![
            GivenFile {
                number: 1,
                name: "a \"b\".log".to_owned().into(),
                earlier: false,
                in_mail: false,
                content: FileContent::Read(b"\0\xff\n".to_vec().into()),
            },
            GivenFile {
                number: 2,
                name: "b".to_owned().into(),
                earlier: true,
                in_mail: false,
                content: FileContent::Left(LeftOut::Large),
            },
        ],
    };
    assert_eq!(
        serde_json::from_str::<ChatTask>(&serde_json::to_string(&task)?)?,
        task
    );
    let news = news(TaskNewsKind::RequestMerged {
        request: "https://github.com/ada/shop/pull/7"
            .parse()
            .expect("a request"),
    });
    assert_eq!(
        serde_json::from_str::<News>(&serde_json::to_string(&news)?)?,
        news
    );
    let question = TeamQuestion {
        message: task.message,
        thread: task.thread,
        by: task.by,
        words: task.words,
        context: task.context,
        files: task.files,
    };
    assert_eq!(
        serde_json::from_str::<TeamQuestion>(&serde_json::to_string(&question)?)?,
        question
    );
    for asked in [Asked::Taken, Asked::TooLong { most: 9 }] {
        assert_eq!(
            serde_json::from_str::<Asked>(&serde_json::to_string(&asked)?)?,
            asked
        );
    }
    for kind in [answered("At six."), QuestionNewsKind::Declined] {
        let news = heard("U0ADA", "", 1).became(kind);
        assert_eq!(
            serde_json::from_str::<News>(&serde_json::to_string(&news)?)?,
            news
        );
    }
    let forget = heard("U0ADA", "", 1).forgotten();
    assert_eq!(
        serde_json::from_str::<News>(&serde_json::to_string(&forget)?)?,
        forget
    );
    Ok(())
}
