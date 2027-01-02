//! `co task new`: the manager of an open task opens another, pinned to a commit on origin's main, and an empty store
//! takes its first task from any session; each refusal writes nothing.

use std::{
    fs,
    path::Path,
    slice,
};

use co_core::{
    Assigned,
    Body,
    ChatMessage,
    ChatPerson,
    Chatted,
    MANAGER,
    RowCancelled,
    RowsDesigned,
    Sha,
    WordId,
};
use co_fixtures::{
    github::FakeGitHub,
    tasks::{
        repositories,
        step,
    },
};
use co_review::{
    company::{
        CompanyError,
        NewTask,
        Pin,
    },
    plan::{
        HandFile,
        Rewrite,
    },
    split::SplitAnswer,
    worded::WordAnswer,
};
use co_store::{
    Plan,
    goal::Goal,
    order::Subtask,
    roster::Session,
    task::{
        Step,
        Task,
        TaskFile,
        Tasks,
    },
};

use crate::{
    fixture::{
        Desk,
        HOLDS_TOKEN,
        Outcome,
        Refused,
        SECOND_REPO,
        member,
        token,
    },
    repos::repos,
};

/// A commit on origin's main.
pub(crate) const PIN: &str = "0123456789abcdef0123456789abcdef01234567";
/// A commit of the clone that origin's main lacks: a branch head.
const BRANCH: &str = "89abcdef0123456789abcdef0123456789abcdef";
/// What a refusal for a missing answer names the opener's command by.
const AGAIN: &str = "`co task new … --differs \"<…>\"`";
/// What the tasks of this suite are for.
const GOAL: &str = "Postcards for the shop.";

/// [`GOAL`] as a task's intake holds it.
fn goal() -> Goal {
    Goal::said(GOAL).expect("a goal")
}

/// A full sha the clone does not hold.
const UNKNOWN: &str = "fedcba9876543210fedcba9876543210fedcba98";

/// A clone whose origin's main holds `PIN`, and that holds `BRANCH` off main.
fn github() -> FakeGitHub {
    FakeGitHub {
        commits: [PIN, BRANCH]
            .map(|sha| (sha.to_owned(), sha.to_owned()))
            .into(),
        main: [PIN.to_owned()].into(),
        ..FakeGitHub::default()
    }
}

impl Desk {
    /// `key` opening "Postcards" on [`SECOND_REPO`] at `pin`.
    pub(crate) fn opens(&self, key: &str, pin: &str) -> Result<Task, CompanyError> {
        let new = NewTask {
            title: "Postcards",
            repos: &repos(&["Acme/Infra"]),
            pin: &pin.parse::<Pin>()?,
            chatted: None,
            goal: &goal(),
            differs: None,
            into: None,
            again: AGAIN,
        };
        self.co(key).new_task(&new, &github(), Path::new("main"))
    }

    /// How many tasks the store holds.
    fn count(&self) -> Outcome<usize> {
        Ok(self.store().tasks()?.tasks.len())
    }
}

/// A title, a goal or what differs that holds a credential opens no task. Break: drop the check of any one of them.
#[test]
fn words_that_hold_a_credential_open_no_task() -> Outcome {
    let desk = Desk::open()?;
    let held = format!("Postcards {}", token());
    let held_goal = Goal::said(&held).expect("a goal");
    let cases = [
        (held.as_str(), goal(), None),
        ("Postcards", held_goal, None),
        ("Postcards", goal(), Some(held.as_str())),
    ];
    for (title, said, differs) in cases {
        let new = NewTask {
            title,
            repos: &repos(&["Acme/Infra"]),
            pin: &PIN.parse::<Pin>()?,
            chatted: None,
            goal: &said,
            differs,
            into: None,
            again: AGAIN,
        };
        let opened = desk
            .co("manager")
            .new_task(&new, &github(), Path::new("main"));
        assert_eq!(opened.refused(), HOLDS_TOKEN, "{title}, {differs:?}");
    }
    assert_eq!(desk.count()?, 1);
    Ok(())
}

/// The manager of an open task opens a new one under the next id, on its repos lowercase, pinned and managed by it,
/// its intake filled from the templates. Break: drop the `Pinned` append, and the task has no pin.
#[test]
fn the_manager_of_an_open_task_opens_one_pinned_and_managing_it() -> Outcome {
    let desk = Desk::open()?;
    let task = desk.opens("manager", PIN)?;
    assert_ne!(task.id, desk.task);
    assert_eq!(task.repos, repositories(&[SECOND_REPO]));
    assert_eq!(task.pin.as_ref().map(Sha::as_str), Some(PIN));
    assert_eq!(task.role_of(&member("manager")), Some(MANAGER));
    assert!(
        desk.store()
            .text(&task.id, TaskFile::Intake)?
            .contains("Postcards")
    );
    assert_eq!(
        desk.store().load(&task.id)?.pin.as_ref().map(Sha::as_str),
        Some(PIN)
    );
    Ok(())
}

/// A session that manages no open task opens none. Break: drop the manager check, and a developer opens one.
#[test]
fn a_session_that_manages_no_open_task_opens_none() -> Outcome {
    let desk = Desk::open()?;
    assert_eq!(
        desk.opens("developer", PIN).refused(),
        "only the manager opens a task: this session manages no open task."
    );
    assert_eq!(desk.count()?, 1);
    Ok(())
}

/// An empty store takes its first task from any session, which then manages it. Break: hold the empty store to the
/// manager check too, and no first task opens.
#[test]
fn an_empty_store_takes_its_first_task_from_any_session() -> Outcome {
    let desk = Desk::empty()?;
    let task = desk.opens("developer", PIN)?;
    assert_eq!(task.id, "T-0001");
    assert_eq!(task.role_of(&member("developer")), Some(MANAGER));
    Ok(())
}

/// A first task opened outside every session has no manager; the first session that opens another one manages both, and
/// from then on only it opens tasks. The first task has a row to take, and one that a session opened has none. Breaks:
/// open the first task without a row; make the daemon its manager; leave the first task without one; or let each
/// session that comes manage the store.
#[test]
fn the_first_session_manages_a_first_task_that_no_session_opened() -> Outcome {
    let desk = Desk::empty()?;
    let mut nobody = desk.co("developer");
    nobody.session = Session::watcher();
    let title = "The first change";
    let new = NewTask {
        title,
        repos: &repos(&["Acme/Infra"]),
        pin: &PIN.parse::<Pin>()?,
        chatted: None,
        goal: &Goal::said("A change is on the main branch.").expect("a goal"),
        differs: None,
        into: None,
        again: AGAIN,
    };
    let first = nobody.new_task(&new, &github(), Path::new("main"))?;
    assert!(first.members.is_empty(), "{:?}", first.members);
    assert!(
        nobody
            .new_task(&new, &github(), Path::new("main"))
            .refused()
            .starts_with("only the manager opens a task"),
    );

    let second = desk.opens("developer", PIN)?;

    let plan = desk.store().text(&first.id, TaskFile::Plan)?;
    let rows = Plan::from(plan.as_str()).open_rows();
    let free: Vec<_> = rows.iter().map(|row| (row.id(), row.free_for())).collect();
    assert_eq!(free, [("First", Some("developer"))], "{plan}");
    let second_plan = desk.store().text(&second.id, TaskFile::Plan)?;
    assert!(Plan::from(second_plan.as_str()).open_rows().is_empty());
    for task in [&first.id, &second.id] {
        let task = desk.store().load(task)?;
        assert_eq!(task.role_of(&member("developer")), Some(MANAGER));
    }
    assert_eq!(
        desk.opens("reviewer", PIN).refused(),
        "only the manager opens a task: this session manages no open task."
    );
    Ok(())
}

/// Break: ask only the tasks whether somebody manages them.
#[test]
fn a_second_task_waits_for_the_manager_of_the_staff() -> Outcome {
    let desk = Desk::empty()?;
    let mut nobody = desk.co("developer");
    nobody.session = Session::watcher();
    let new = NewTask {
        title: "The first change",
        repos: &repos(&["Acme/Infra"]),
        pin: &PIN.parse::<Pin>()?,
        chatted: None,
        goal: &Goal::said("A change is on the main branch.").expect("a goal"),
        differs: None,
        into: None,
        again: AGAIN,
    };
    nobody.new_task(&new, &github(), Path::new("main"))?;
    desk.hire("lead", MANAGER, "claude")?;
    assert_eq!(
        desk.opens("developer", PIN).refused(),
        "only the manager opens a task: this session manages no open task."
    );
    desk.opens("lead", PIN)?;
    Ok(())
}

/// A pin that is not a full commit, is off origin's main, or is no commit of the clone is refused, and nothing is
/// written. Break: take any text as a `Pin`, and the short pin is refused as an unknown commit instead.
#[test]
fn a_pin_short_off_main_or_unknown_is_refused() -> Outcome {
    let desk = Desk::open()?;
    assert_eq!(
        desk.opens("manager", "0123456").refused(),
        "a pin is a full 40-character company commit, not \"0123456\""
    );
    assert_eq!(
        desk.opens("manager", BRANCH).refused(),
        format!(
            "{BRANCH} is not on origin's main; a pin is a merged commit, main's head at intake"
        )
    );
    assert_eq!(
        desk.opens("manager", UNKNOWN).refused(),
        format!(
            "{UNKNOWN} is not a commit of this repository; a pin is a company commit on main"
        )
    );
    assert_eq!(desk.count()?, 1);
    Ok(())
}

/// `co plan <new id> intake.md` writes the new task's intake as its manager; its team lead's write is refused. Break:
/// let the team lead write the intake.
#[test]
fn the_manager_writes_the_new_task_s_intake_and_its_team_lead_does_not() -> Outcome {
    let desk = Desk::open()?;
    let task = desk.opens("manager", PIN)?;
    let intake = "# Intake\n\n- **The owner, 2026-12-18T13:00Z, chat:** \"Postcards in every room.\"\n";
    let id = task.id.parse()?;
    let rewrite = |text| Rewrite {
        task_id: &id,
        file: HandFile::Intake,
        text,
        base: None,
        same: &[],
        split: SplitAnswer::Missing,
        word: WordAnswer::Missing,
        steps: &[],
    };
    let lead = Assigned {
        role: "team-lead".into(),
        member: "local_team-lead".into(),
        name: "dry-team-lead".into(),
        repo: None,
        reviews: String::new(),
    };
    desk.write_to(&task.id, "manager", lead)?;
    assert_eq!(
        desk.co("team-lead")
            .plan(&rewrite("# Intake\n\nmine"))
            .refused(),
        format!(
            "this belongs to manager; this session is team-lead in {}.",
            task.id
        )
    );
    desk.co("manager").plan(&rewrite(intake))?;
    assert_eq!(desk.store().text(&task.id, TaskFile::Intake)?, intake);
    Ok(())
}

/// A task from a chat names its message in the write that opens it, and one message opens one task. Break: write it
/// after the pin, or open a second task for it.
#[test]
fn a_message_of_a_chat_opens_one_task() -> Outcome {
    let desk = Desk::open()?;
    let chatted = chatted("1766000002.000100")?;
    let new = NewTask {
        title: "Postcards",
        repos: &repos(&["Acme/Infra"]),
        pin: &PIN.parse::<Pin>()?,
        chatted: Some(&chatted),
        goal: &goal(),
        differs: None,
        into: None,
        again: AGAIN,
    };
    let opened = desk
        .co("manager")
        .new_task(&new, &github(), Path::new("main"))?;
    let read = desk.store().load(&opened.id)?;
    assert_eq!(read.chatted, slice::from_ref(&chatted));
    let bodies: Vec<&Body> = read.events.iter().map(|event| &event.body).collect();
    assert!(
        matches!(
            bodies[..],
            [
                Body::Created(_),
                Body::Joined(_),
                Body::Chatted(_),
                Body::Pinned(_)
            ]
        ),
        "{bodies:?}"
    );
    let again = desk
        .co("manager")
        .new_task(&new, &github(), Path::new("main"));
    assert_eq!(
        again.refused(),
        format!("{} is open for that message already.", opened.id)
    );
    Ok(())
}

/// The Slack message at `time`, in a thread, that gives a task.
pub(crate) fn chatted(time: &str) -> Outcome<Chatted> {
    let message = |time: &str| -> Outcome<ChatMessage> {
        Ok(ChatMessage::Slack {
            conversation: "T0EXAMPLE/C0TEAM".parse()?,
            time: time.parse()?,
        })
    };
    Ok(Chatted {
        message: message(time)?,
        thread: message("1766000001.000100")?,
        from: ChatPerson::Slack {
            person: "T0EXAMPLE/U0ADA".parse()?,
        },
        row: None,
    })
}

/// What two tasks below are for, much the same.
const QUESTIONS: &str = "Every member reads the open questions of a task on its page, each with who asked it and since \
                         when, and answers them there.";
const ASKED: &str = "Every member reads the open questions of a task on its page, each with who asked it and since \
                     when, and answers them from the page too.";

impl Desk {
    /// The manager's new task for `said`, with `differs`, or into the task `into` with `chatted`.
    fn opened(
        &self,
        said: &str,
        differs: Option<&str>,
        into: Option<&str>,
        chatted: Option<&Chatted>,
    ) -> Result<Task, CompanyError> {
        let goal = Goal::said(said).expect("a goal");
        let new = NewTask {
            title: "Questions",
            repos: &repos(&["Acme/Infra"]),
            pin: &PIN.parse::<Pin>()?,
            chatted,
            goal: &goal,
            differs,
            into,
            again: AGAIN,
        };
        self.co("manager")
            .new_task(&new, &github(), Path::new("main"))
    }
}

/// A task's goal is written as its intake's `Goal`, so intake asks for it no second time. Break: leave `$goal` unfilled.
#[test]
fn a_new_task_s_goal_stands_in_its_intake() -> Outcome {
    let desk = Desk::open()?;
    let task = desk.opened(QUESTIONS, None, None, None)?;
    let intake = desk.store().text(&task.id, TaskFile::Intake)?;
    assert_eq!(
        Goal::of(&intake).map(|goal| goal.whole),
        Some(QUESTIONS.to_owned())
    );
    Ok(())
}

/// A goal near an open task's is refused, naming it and the command again, until the opener says what differs, which
/// the task's creation keeps. Breaks: hold no goal against the open tasks; or keep no answer.
#[test]
fn a_goal_near_an_open_task_is_asked_what_differs() -> Outcome {
    let desk = Desk::open()?;
    let first = desk.opened(QUESTIONS, None, None, None)?;
    let count = desk.count()?;

    let refused = desk.opened(ASKED, None, None, None).refused();
    assert!(
        refused.contains(&format!("- {}: Questions\n", first.id)),
        "{refused}"
    );
    assert!(refused.ends_with(AGAIN), "{refused}");
    assert_eq!(desk.count()?, count);

    let differs = "It is answered on the phone.";
    let second = desk.opened(ASKED, Some(differs), None, None)?;
    let Some(Body::Created(created)) = second.events.first().map(|event| &event.body)
    else {
        panic!("a task begins with its creation");
    };
    assert_eq!(created.differs.as_deref(), Some(differs));
    assert!(
        desk.opened("Postcards for the shop, printed weekly.", None, None, None)
            .is_ok()
    );
    Ok(())
}

/// `--into` gives the chat's message to the open task and opens none; without a message there is nothing to give.
/// Breaks: open a task all the same; or let `--into` pass without a message.
#[test]
fn a_message_goes_into_an_open_task_in_place_of_a_new_one() -> Outcome {
    let desk = Desk::open()?;
    let first = desk.opened(QUESTIONS, None, None, None)?;
    let count = desk.count()?;
    let message = chatted("1766000003.000100")?;

    let into = desk.opened(ASKED, None, Some(&first.id), Some(&message))?;
    assert_eq!(into.id, first.id);
    assert_eq!(into.chatted, [message]);
    assert_eq!(desk.count()?, count);
    let refused = desk.opened(ASKED, None, Some(&first.id), None).refused();
    assert!(
        refused.starts_with("--into carries the chat's message"),
        "{refused}"
    );
    Ok(())
}

/// Breaks: take a second message without a row, whose thread would hear nothing; give two messages one row, and a cancel of
/// one ends both, also by a row that a design split off; let the second take the first one's place; or guess which one's thread a row is named for.
#[test]
fn a_task_takes_several_messages_each_with_a_row_of_its_own() -> Outcome {
    let desk = Desk::open()?;
    let first = chatted("1766000003.000100")?;
    let task = desk.opened(QUESTIONS, None, None, Some(&first))?;
    let plan = "| task | owner | state |\n|---|---|---|\n| Door | free (developer) | open |\n\
                | Wall | free (developer) | open |\n| Roof | free (developer) | open |\n";
    fs::write(desk.store().root().join(&task.id).join("plan.md"), plan)?;
    let of = |time: &str, row: &str| -> Outcome<Chatted> {
        Ok(Chatted {
            row: Some(row.to_owned()),
            ..chatted(time)?
        })
    };
    let into =
        |message: &Chatted| desk.opened(ASKED, None, Some(&task.id), Some(message));
    let refused = into(&chatted("1766000004.000100")?).refused();
    assert!(refused.contains("with --row"), "{refused}");
    let door = of("1766000004.000100", "Door")?;
    assert_eq!(into(&door)?.chatted, [first, door.clone()]);
    let refused = into(&of("1766000005.000100", "Door")?).refused();
    assert!(refused.contains("another message"), "{refused}");

    let row = |row: &str| Subtask {
        task: task.id.parse().expect("a task"),
        row: row.to_owned(),
    };
    let mut manager = desk.co("manager");
    let refused = manager.name_thread_row(&row("Door"), None).refused();
    assert!(refused.contains("another message"), "{refused}");
    let wall = of("1766000003.000100", "Wall")?;
    let named = manager.name_thread_row(&row("Wall"), None)?;
    assert_eq!(named.chatted, [wall.clone(), door.clone()]);
    let refused = manager.name_thread_row(&row("Roof"), None).refused();
    assert!(refused.contains("--slack"), "{refused}");
    let named = manager.name_thread_row(&row("Roof"), Some(&door.message))?;
    assert_eq!(named.chatted, [wall, of("1766000004.000100", "Roof")?]);

    let split = RowsDesigned {
        rows: vec!["Door".to_owned()],
        of: "Roof".to_owned(),
        url: "https://github.com/acme/shop/pull/7".parse()?,
        commit: PIN.parse()?,
    };
    desk.write_to(&task.id, "manager", split)?;
    let refused = into(&of("1766000005.000100", "Door")?).refused();
    assert!(refused.contains("another message"), "{refused}");
    Ok(())
}

/// Breaks: refuse a row that was cancelled since the message; or name one for a thread that heard the task's end.
#[test]
fn a_thread_s_row_may_be_cancelled_and_its_task_not_closed() -> Outcome {
    let desk = Desk::open()?;
    let of = Subtask {
        task: desk.task.parse().expect("a task"),
        row: "Wall".to_owned(),
    };
    let plan = "| task | owner | state |\n|---|---|---|\n| Wall | free (developer) | dropped |\n";
    fs::write(desk.path("plan.md"), plan)?;
    let message = chatted("1766000003.000100")?;
    desk.opened(ASKED, None, Some(&desk.task), Some(&message))?;
    let cancelled = RowCancelled {
        row: "Wall".to_owned(),
        state: Some("open".to_owned()),
        word: WordId::after(0),
    };
    desk.write_as("manager", cancelled)?;
    let named = desk.co("manager").name_thread_row(&of, None)?;
    assert_eq!(named.chatted[0].row.as_deref(), Some("Wall"));
    desk.write_as("manager", step(Step::Done, "painted"))?;
    let refused = desk.co("manager").name_thread_row(&of, None).refused();
    assert!(refused.contains("is closed"), "{refused}");
    Ok(())
}

/// Breaks: take a row that the plan does not hold; let a member who does not manage the task name one; or forget the
/// message.
#[test]
fn a_thread_s_row_is_an_open_one_that_the_manager_names() -> Outcome {
    let desk = Desk::open()?;
    let of = |row: &str| Subtask {
        task: desk.task.parse().expect("a task"),
        row: row.to_owned(),
    };
    let mut manager = desk.co("manager");
    let plan = "| task | owner | state |\n|---|---|---|\n| Door | free (developer) | open |\n\
                | Wall | free (developer) | done |\n";
    fs::write(desk.path("plan.md"), plan)?;
    let refused = manager.name_thread_row(&of("Door"), None).refused();
    assert!(refused.contains("took no message"), "{refused}");
    let message = |row: &str| -> Outcome<Chatted> {
        Ok(Chatted {
            row: Some(row.to_owned()),
            ..chatted("1766000003.000100")?
        })
    };
    let into = Some(desk.task.as_str());
    for row in ["Wall", "Roof"] {
        let refused = desk
            .opened(ASKED, None, into, Some(&message(row)?))
            .refused();
        assert!(refused.contains("has no open row"), "{refused}");
    }
    desk.opened(ASKED, None, into, Some(&chatted("1766000003.000100")?))?;
    for row in ["Wall", "Roof"] {
        let refused = manager.name_thread_row(&of(row), None).refused();
        assert!(refused.contains("would hear nothing"), "{refused}");
    }
    assert!(
        desk.co("team-lead")
            .name_thread_row(&of("Door"), None)
            .is_err()
    );
    let named = manager.name_thread_row(&of("Door"), None)?;
    assert_eq!(named.chatted, [message("Door")?]);
    Ok(())
}
