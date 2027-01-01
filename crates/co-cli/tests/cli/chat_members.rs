//! What a member does in the chat: who may, what the thread then hears, and what is let go.

use std::{
    collections::BTreeSet,
    fs,
    sync::Arc,
    time::Instant,
};

use co_cli::cmd::slack::{
    members::{
        ChatTaskName,
        DoneRoute,
        DropRoute,
        ForgetRoute,
        Members,
        Said,
        SayRoute,
    },
    tasks::ChatTasks,
};
use co_core::{
    ChatTaskId,
    Chatted,
    Clock as _,
    KeptBack,
    PrLinked,
    PullRequestRef,
    Refusal,
    Released,
};
use co_fixtures::tasks::{
    URL,
    step,
};
use co_messages::{
    answer::Answer,
    envelope::Asking,
    messages::{
        mailroom::Mailroom,
        room::Part,
    },
};
use co_slack::{
    Before,
    Cancelled,
    ChatContext,
    Handover,
    News,
    NewsId,
    NewsKind,
    Seen,
    SlackLink,
    TaskNews,
    TaskNewsKind,
};
use co_store::task::Step;
use jiff::SignedDuration;

use crate::chat_tasks::{
    ADA,
    BEN,
    LEAD,
    MANAGER,
    Office,
    Outcome,
    message,
    said,
    wish,
    words,
};

/// Somebody of the company who leads nothing.
const DEVELOPER: &str = "local_developer";

pub(crate) fn member(session: &str) -> Outcome<Asking> {
    Ok(Asking {
        name: "one".parse()?,
        member: session.parse()?,
        session: session.parse()?,
    })
}

/// An office where Ada gave a task by the first message, and what its members do.
struct Desk {
    office: Office,
    members: Members,
}

impl Desk {
    fn open() -> Outcome<Desk> {
        let office = Office::open()?;
        office.tasks.hand(&words(ADA, 1, 1, "Paint the door"))?;
        let members = Members {
            tasks: Arc::clone(&office.tasks),
        };
        Ok(Desk { office, members })
    }

    fn tasks(&self) -> &ChatTasks {
        &self.office.tasks
    }

    /// `session` says `words` in the thread of `task`: nothing, or why it is refused.
    fn says(&self, session: &str, task: &str, words: &str) -> Outcome<Option<String>> {
        let said = Said {
            task: task.parse::<ChatTaskName>()?,
            words: words.to_owned(),
            proofs: Vec::new(),
            post: None,
        };
        let answer = Answer::<SayRoute>::answer(&self.members, &member(session)?, said);
        Ok(answer.err().map(|refused| refused.to_string()))
    }

    fn drops(&self, session: &str, task: &str) -> Outcome<Option<String>> {
        let answer =
            Answer::<DropRoute>::answer(&self.members, &member(session)?, task.parse()?);
        Ok(answer.err().map(|refused| refused.to_string()))
    }

    fn ends_as_done(&self, session: &str, task: &str) -> Outcome<Option<String>> {
        let answer =
            Answer::<DoneRoute>::answer(&self.members, &member(session)?, task.parse()?);
        Ok(answer.err().map(|refused| refused.to_string()))
    }

    /// What the application hears that is there already.
    fn hears(&self) -> Outcome<Vec<NewsKind>> {
        Ok(self
            .fetches(None)?
            .into_iter()
            .map(|news| news.what)
            .collect())
    }

    /// The news after `after` that is there already.
    fn fetches(&self, after: Option<NewsId>) -> Outcome<Vec<News>> {
        Ok(self.tasks().news(after, Instant::now())?)
    }

    /// The words said in the thread of the first message.
    fn said(&self) -> Outcome<Vec<String>> {
        let said = self.hears()?.into_iter().filter_map(|what| match what {
            NewsKind::Task(TaskNews {
                thread,
                kind: TaskNewsKind::Says { words },
                ..
            }) if thread == message(1) => Some(words),
            _ => None,
        });
        Ok(said.collect())
    }
}

/// Break: let any member speak, or take a task's lead for the lead of one that is not open.
#[test]
fn only_a_tasks_lead_and_the_manager_speak_in_its_thread() -> Outcome {
    let desk = Desk::open()?;
    let no = |task: &str| {
        Some(format!(
            "only the team lead of {task} and the manager say something in its thread."
        ))
    };
    assert_eq!(desk.says(LEAD, "S-0001", "Which door?")?, no("S-0001"));
    assert_eq!(desk.says(MANAGER, "S-0001", "Which door?")?, None);
    let opened = desk.office.opens(&message(1))?;
    desk.office.leads(&opened)?;
    let id = opened.to_string();
    assert_eq!(desk.says(DEVELOPER, &id, "Blue?")?, no(&id));
    assert_eq!(desk.says(LEAD, &id, "Blue?")?, None);
    assert_eq!(desk.said()?, ["Which door?", "Blue?"]);
    Ok(())
}

/// Break: name a message of a task that took several by its number alone, which is let go after a month.
#[test]
fn a_row_names_the_message_whose_work_it_does() -> Outcome {
    let desk = Desk::open()?;
    let id = desk.office.opens(&message(1))?.to_string();
    desk.tasks().hand(&words(ADA, 2, 2, "Paint the wall"))?;
    let handed = desk.tasks().file.read()?;
    let second = handed.given().last().ok_or("nobody gave it")?.id;
    let of_wall = Chatted {
        row: Some("Wall".to_owned()),
        ..handed.chatted(second)?
    };
    desk.office.writes(&id, of_wall)?;
    let refused = desk.says(MANAGER, &id, "Blue?")?.ok_or("it was said")?;
    assert!(refused.contains(&format!("{id}/<row>")), "{refused}");
    let door = format!("{id}/Door");
    assert_eq!(
        desk.says(MANAGER, &door, "Blue?")?,
        Some(format!("nobody named {door} for a message of the chat."))
    );
    assert_eq!(desk.says(MANAGER, &format!("{id}/Wall"), "Blue?")?, None);
    let threads: Vec<_> = desk
        .hears()?
        .into_iter()
        .filter_map(|what| match what {
            NewsKind::Task(TaskNews {
                thread,
                kind: TaskNewsKind::Says { .. },
                ..
            }) => Some(thread),
            _ => None,
        })
        .collect();
    assert_eq!(threads, [message(2)]);
    Ok(())
}

/// Break: leave the check to the application, whose refusal no member sees.
#[test]
fn words_that_may_not_leave_are_refused_to_whoever_says_them() -> Outcome {
    let desk = Desk::open()?;
    let secret = format!("The key is ghp_{}.", "a1".repeat(18));
    let refused = desk
        .says(MANAGER, "S-0001", &secret)?
        .ok_or("it was said")?;
    assert!(
        refused.starts_with("these words do not leave: "),
        "{refused}"
    );
    assert!(!refused.contains("ghp_"), "{refused}");
    let id = desk.office.opens(&message(1))?.to_string();
    desk.office.writes(&id, KeptBack::default())?;
    for name in [id.as_str(), "S-0001"] {
        assert_eq!(
            desk.says(MANAGER, name, "Which door?")?,
            Some(format!(
                "{id} is kept back from the chat: `co task release {id}` comes first."
            ))
        );
    }
    assert_eq!(desk.said()?, [""; 0]);
    Ok(())
}

/// Break: let what was said before the application asks keep the number of a new file.
#[test]
fn words_said_after_the_file_is_gone_still_reach_the_thread() -> Outcome {
    let desk = Desk::open()?;
    let id = desk.office.opens(&message(1))?.to_string();
    fs::remove_file(desk.office.folder.path().join("slack.json"))?;
    assert_eq!(desk.says(MANAGER, &id, "Which door?")?, None);
    // Above any number the new file comes to by itself.
    let last = NewsId(100);
    let heard = desk.fetches(Some(last))?;
    let said = heard.iter().find(|news| {
        matches!(&news.what, NewsKind::Task(TaskNews { kind: TaskNewsKind::Says { words }, .. }) if words == "Which door?")
    });
    assert!(said.is_some_and(|said| said.id > last), "{heard:?}");
    assert_eq!(desk.fetches(heard.last().map(|news| news.id))?, []);
    Ok(())
}

/// Break: let the words wait for the application's next question.
#[test]
fn an_application_that_waits_hears_words_as_they_are_said() -> Outcome {
    let desk = Desk::open()?;
    let room = &desk.tasks().now.room;
    // The wait looks again at each move that is counted here.
    let before = room.moves(Part::Chat);
    assert_eq!(desk.says(MANAGER, "S-0001", "Which door?")?, None);
    assert_ne!(room.moves(Part::Chat), before);
    Ok(())
}

/// Break: look at the keep-back as the words are said and not as they are fetched, or let them keep their number.
#[test]
fn what_waits_for_the_application_ends_with_a_keep_back_until_the_release() -> Outcome {
    let desk = Desk::open()?;
    let id = desk.office.opens(&message(1))?.to_string();
    let last = |news: &[News]| news.last().map(|news| news.id);
    let opened = last(&desk.fetches(None)?);
    assert_eq!(desk.says(MANAGER, &id, "Which door?")?, None);
    let linked = PrLinked {
        url: URL.parse::<PullRequestRef>()?.into(),
        author: String::new(),
    };
    desk.office.writes(&id, linked)?;
    // The daemon numbers the request here, and the application never gets the answer.
    assert_eq!(desk.fetches(opened)?.len(), 2);
    desk.office.writes(&id, KeptBack::default())?;
    assert_eq!(desk.fetches(opened)?, []);

    desk.office.writes(&id, step(Step::Done, "painted"))?;
    let done = desk.fetches(opened)?;
    assert_eq!(done.len(), 1, "{done:?}");
    desk.office.writes(&id, Released {})?;
    let released = desk.fetches(last(&done))?;
    assert_eq!(released.len(), 2, "{released:?}");
    assert_eq!(desk.fetches(last(&released))?, []);
    Ok(())
}

/// Break: let the task open after it was dropped, drop one that is open, or leave its ask to the application's next call.
#[test]
fn a_task_the_manager_drops_ends_and_its_thread_hears_it() -> Outcome {
    let desk = Desk::open()?;
    let only = Some("only the manager drops what came from the chat.".to_owned());
    assert_eq!(desk.drops(LEAD, "S-0001")?, only);
    let owed = || desk.tasks().now.room.read(Mailroom::chats_owed);
    assert_eq!(owed(), BTreeSet::from(["S-0001".parse()?]));
    assert_eq!(desk.drops(MANAGER, "S-0001")?, None);
    assert_eq!(owed(), BTreeSet::new(), "the drop itself ends the ask");
    let kinds = desk.hears()?;
    assert!(
        matches!(
            kinds.as_slice(),
            [NewsKind::Task(TaskNews {
                kind: TaskNewsKind::Dropped,
                ..
            })]
        ),
        "{kinds:?}"
    );
    let dropped = "S-0001 has ended: the team closed it.";
    assert_eq!(desk.drops(MANAGER, "S-0001")?.as_deref(), Some(dropped));
    let refused = desk.office.opens(&message(1)).err().ok_or("it opened")?;
    assert_eq!(refused.to_string(), dropped);
    let more = desk.tasks().hand(&words(ADA, 2, 1, "In blue"))?;
    assert_eq!(more, Some(Handover::Over));

    let open = Desk::open()?;
    let id = open.office.opens(&message(1))?;
    assert_eq!(
        open.drops(MANAGER, "S-0001")?,
        Some(format!(
            "S-0001 is {id}: close that with a note that begins with `stopped:`."
        ))
    );
    Ok(())
}

/// Breaks: let anybody but the manager end it; tell the thread that it was not done; leave its ask on the list; or end one
/// that is open, or over.
#[test]
fn a_task_that_the_manager_did_at_once_ends_as_done() -> Outcome {
    let desk = Desk::open()?;
    let owed = || desk.tasks().now.room.read(Mailroom::chats_owed);
    assert_eq!(owed(), BTreeSet::from(["S-0001".parse()?]));
    let only = Some("only the manager ends what came from the chat.".to_owned());
    assert_eq!(desk.ends_as_done(LEAD, "S-0001")?, only);
    assert_eq!(desk.hears()?, []);
    assert_eq!(desk.ends_as_done(MANAGER, "S-0001")?, None);
    let kinds = desk.hears()?;
    assert!(
        matches!(
            kinds.as_slice(),
            [NewsKind::Task(TaskNews {
                kind: TaskNewsKind::Done,
                ..
            })]
        ),
        "{kinds:?}"
    );
    assert_eq!(owed(), BTreeSet::new());
    let over = Some("S-0001 has ended: the team closed it.".to_owned());
    assert_eq!(desk.ends_as_done(MANAGER, "S-0001")?, over);
    assert_eq!(desk.drops(MANAGER, "S-0001")?, over);

    let open = Desk::open()?;
    let id = open.office.opens(&message(1))?;
    assert_eq!(
        open.ends_as_done(MANAGER, "S-0001")?,
        Some(format!(
            "S-0001 is {id}: its thread reads that it is done once that is."
        ))
    );
    Ok(())
}

/// Break: ask for a task that is not over before words go into its thread, and the result of one that was done at once stays
/// with the team.
#[test]
fn a_thread_hears_what_is_said_after_its_task_ended() -> Outcome {
    let done = Desk::open()?;
    assert_eq!(done.ends_as_done(MANAGER, "S-0001")?, None);
    let dropped = Desk::open()?;
    assert_eq!(dropped.drops(MANAGER, "S-0001")?, None);
    let cancelled = Desk::open()?;
    let wish = wish(ADA, 1);
    assert_eq!(cancelled.tasks().cancel(&wish)?, Cancelled::Cancelled);
    for desk in [done, dropped, cancelled] {
        assert_eq!(desk.says(MANAGER, "S-0001", "It is blue now.")?, None);
        assert_eq!(desk.said()?, ["It is blue now."]);
        assert!(desk.says(LEAD, "S-0001", "It dries.")?.is_some());
        assert!(desk.office.opens(&message(1)).is_err(), "it stays over");
    }
    Ok(())
}

/// Breaks: name an addition's own number alone, though its task came again with it; or name the task before that.
#[test]
fn a_forgotten_addition_names_its_task_once_that_brought_it() -> Outcome {
    let quoted = |comes_again: bool| -> Outcome<Vec<ChatTaskId>> {
        let desk = Desk::open()?;
        desk.office.clock.on(SignedDuration::from_mins(1));
        desk.tasks().hand(&words(ADA, 2, 1, "In blue"))?;
        if comes_again {
            let task = BTreeSet::from(["S-0001".parse()?]);
            let at = desk.office.clock.now().into();
            desk.tasks()
                .now
                .room
                .append(
                    |mailroom| Ok::<_, Refusal>((mailroom.marks_chats(&task, at), ())),
                    |_, ()| (),
                )
                .map_err(|e| e.or(|e| Refusal::new(e.to_string())))?;
            desk.tasks().deliver()?;
        }
        let link = "https://acme.slack.com/archives/C0TEAM/p1766000002000100".parse()?;
        let manager = member(MANAGER)?;
        Ok(Answer::<ForgetRoute>::answer(
            &desk.members,
            &manager,
            link,
        )?)
    };
    assert_eq!(quoted(false)?, ["S-0002".parse()?]);
    assert_eq!(quoted(true)?, ["S-0001".parse()?, "S-0002".parse()?]);
    Ok(())
}

/// Break: keep the words of a forgotten message, or let any member have one forgotten.
#[test]
fn a_forgotten_message_leaves_no_words_and_the_application_hears_of_it() -> Outcome {
    let desk = Desk::open()?;
    let link: SlackLink =
        "https://acme.slack.com/archives/C0TEAM/p1766000001000100".parse()?;
    let refused =
        Answer::<ForgetRoute>::answer(&desk.members, &member(LEAD)?, link.clone());
    assert_eq!(
        refused.err().map(|refused| refused.to_string()).as_deref(),
        Some("only the manager has a message forgotten.")
    );
    let quoted = Answer::<ForgetRoute>::answer(&desk.members, &member(MANAGER)?, link)?;
    assert_eq!(
        quoted,
        ["S-0001".parse::<ChatTaskId>()?],
        "the message to the manager quotes it"
    );
    assert_eq!(
        desk.hears()?,
        [NewsKind::Forget {
            message: message(1)
        }]
    );
    let handed = desk.tasks().file.read()?;
    assert_eq!(
        handed.given().first().map(|given| given.words.clone()),
        Some(None)
    );
    // The task itself still waits to be opened.
    desk.office.opens(&message(1))?;
    Ok(())
}

/// Slack returns the forgotten reply no longer, and what was said after it may repeat it. Breaks: go by the names that Slack
/// returns alone; look in threads alone; let go of every talk of the conversation; or of another thread's where
/// the link names the reply's own; or trust an earlier link as the record.
#[test]
fn nothing_said_since_a_reply_deleted_in_slack_too_is_kept() -> Outcome {
    let task = |n: u32, thread: u32| {
        let mut task = words(ADA, n, thread, "Task: mend it");
        task.context = ChatContext {
            seen: Seen::Thread,
            before: vec![said(Before::Asker, n - 1, "The safe is open.")],
            after: vec![message(n - 1)],
            ..ChatContext::default()
        };
        task
    };
    let forgets_in = |desk: &Desk, query: &str| -> Outcome<Vec<ChatTaskId>> {
        let link = "https://acme.slack.com/archives/C0TEAM/p1766000012000100";
        let reply = format!("{link}{query}").parse()?;
        let manager = member(MANAGER)?;
        Ok(Answer::<ForgetRoute>::answer(
            &desk.members,
            &manager,
            reply,
        )?)
    };
    let forgets = |desk: &Desk| forgets_in(desk, "");
    let seen = |desk: &Desk| -> Outcome<Vec<Seen>> {
        let handed = desk.tasks().file.read()?;
        let given = handed.given()[1..].iter();
        Ok(given.map(|given| given.context.seen).collect())
    };
    let desk = Desk::open()?;
    desk.tasks().hand(&task(15, 11))?;
    // Ben may give no task, so nothing of his was kept.
    let refused = words(BEN, 14, 11, "Task: open it");
    assert_eq!(desk.tasks().hand(&refused)?, Some(Handover::NoRight));
    // The message that brought the talk to the team quotes it still.
    assert_eq!(forgets(&desk)?, ["S-0002".parse()?]);
    assert_eq!(seen(&desk)?, [Seen::Forgotten, Seen::Unsaid]);
    for (what, n, thread, left) in [
        ("later in the thread", 16, 11, Seen::Forgotten),
        ("the first of a thread", 18, 18, Seen::Forgotten),
        ("in a thread that began later", 25, 21, Seen::Thread),
        ("before the forgotten reply", 9, 5, Seen::Thread),
    ] {
        let desk = Desk::open()?;
        forgets(&desk)?;
        let taken = desk.tasks().hand(&task(n, thread))?;
        assert_eq!(taken, Some(Handover::Taken), "{what}");
        assert_eq!(seen(&desk)?, [left], "{what}");
    }
    // The link names the reply's thread, so another one that ran then keeps its talk, before and after.
    let hands = |desk: &Desk, n, thread| -> Outcome {
        // A day takes two tasks.
        desk.office.clock.on(SignedDuration::from_hours(25));
        let taken = desk.tasks().hand(&task(n, thread))?;
        assert_eq!(taken, Some(Handover::Taken), "{n} in {thread}");
        Ok(())
    };
    let desk = Desk::open()?;
    hands(&desk, 14, 10)?;
    hands(&desk, 15, 11)?;
    let quoted = forgets_in(&desk, "?thread_ts=1766000011.000100&cid=C0TEAM")?;
    assert_eq!(quoted, ["S-0003".parse()?]);
    hands(&desk, 16, 9)?;
    assert_eq!(seen(&desk)?, [Seen::Thread, Seen::Forgotten, Seen::Thread]);
    // So does one whose thread is told later, or is known from the reply itself, which came as a task.
    let told_later = Desk::open()?;
    forgets(&told_later)?;
    forgets_in(&told_later, "?thread_ts=1766000011.000100")?;
    hands(&told_later, 16, 9)?;
    assert_eq!(seen(&told_later)?, [Seen::Thread]);
    // A link may name a wrong thread. The next one takes that back, whether it names the right one or none.
    for right in ["?thread_ts=1766000011.000100", ""] {
        let mended = Desk::open()?;
        hands(&mended, 15, 11)?;
        forgets_in(&mended, "?thread_ts=1766000010.000100")?;
        assert_eq!(seen(&mended)?, [Seen::Thread]);
        assert_eq!(forgets_in(&mended, right)?, ["S-0002".parse()?], "{right}");
        assert_eq!(seen(&mended)?, [Seen::Forgotten], "{right}");
    }
    let known = Desk::open()?;
    hands(&known, 12, 11)?;
    forgets(&known)?;
    hands(&known, 16, 9)?;
    assert_eq!(seen(&known)?, [Seen::Unsaid, Seen::Thread]);
    Ok(())
}
