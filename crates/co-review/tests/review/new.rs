//! `co task new`: the manager of an open task opens another, pinned to a commit on origin's main, and an empty store
//! takes its first task from any session; each refusal writes nothing.

use std::path::Path;

use co_core::{Assigned, Body, ChatMessage, ChatPerson, Chatted, MANAGER};
use co_fixtures::github::FakeGitHub;
use co_review::company::{CompanyError, NewTask, Pin};
use co_review::plan::{HandFile, Rewrite};
use co_store::task::{Task, TaskFile, Tasks};

use crate::fixture::{Desk, HOLDS_TOKEN, Outcome, Refused, SECOND_REPO, member, token};

/// A commit on origin's main.
pub(crate) const PIN: &str = "0123456789abcdef0123456789abcdef01234567";
/// A commit of the clone that origin's main lacks: a branch head.
const BRANCH: &str = "89abcdef0123456789abcdef0123456789abcdef";
/// A full sha the clone does not hold.
const UNKNOWN: &str = "fedcba9876543210fedcba9876543210fedcba98";

/// A clone whose origin's main holds `PIN`, and that holds `BRANCH` off main.
fn github() -> FakeGitHub {
    FakeGitHub {
        commits: [PIN, BRANCH].map(|sha| (sha.to_owned(), sha.to_owned())).into(),
        main: [PIN.to_owned()].into(),
        ..FakeGitHub::default()
    }
}

/// `names` as the command takes them.
fn repos(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// `key` opening "Postcards" on [`SECOND_REPO`] at `pin`.
pub(crate) fn open(desk: &Desk, key: &str, pin: &str) -> Result<Task, CompanyError> {
    let new = NewTask {
        title: "Postcards",
        repos: &repos(&["Acme/Infra"]),
        pin: &pin.parse::<Pin>()?,
        chatted: None,
    };
    desk.co(key).new_task(&new, &github(), Path::new("main"))
}

/// A title that holds a credential opens no task. Break: drop the check of the title.
#[test]
fn a_title_that_holds_a_credential_opens_no_task() -> Outcome {
    let desk = Desk::open()?;
    let new = NewTask {
        title: &format!("Postcards {}", token()),
        repos: &repos(&["Acme/Infra"]),
        pin: &PIN.parse::<Pin>()?,
        chatted: None,
    };
    let opened = desk.co("manager").new_task(&new, &github(), Path::new("main"));
    assert_eq!(opened.refused(), HOLDS_TOKEN);
    assert_eq!(count(&desk)?, 1);
    Ok(())
}

/// How many tasks the store holds.
fn count(desk: &Desk) -> Outcome<usize> {
    Ok(desk.store().tasks()?.tasks.len())
}

/// The manager of an open task opens a new one under the next id, on its repos lowercase, pinned and managed by it,
/// its intake filled from the templates. Break: drop the `Pinned` append, and the task has no pin.
#[test]
fn the_manager_of_an_open_task_opens_one_pinned_and_managing_it() -> Outcome {
    let desk = Desk::open()?;
    let task = open(&desk, "manager", PIN)?;
    assert_ne!(task.id, desk.task);
    assert_eq!(task.repos, [SECOND_REPO]);
    assert_eq!(task.pin.as_deref(), Some(PIN));
    assert_eq!(task.role_of(&member("manager")), Some(MANAGER));
    assert!(desk.store().text(&task.id, TaskFile::Intake)?.contains("Postcards"));
    assert_eq!(desk.store().load(&task.id)?.pin.as_deref(), Some(PIN));
    Ok(())
}

/// A session that manages no open task opens none. Break: drop the manager check, and a developer opens one.
#[test]
fn a_session_that_manages_no_open_task_opens_none() -> Outcome {
    let desk = Desk::open()?;
    assert_eq!(
        open(&desk, "developer", PIN).refused(),
        "only the manager opens a task: this session manages no open task."
    );
    assert_eq!(count(&desk)?, 1);
    Ok(())
}

/// An empty store takes its first task from any session, which then manages it. Break: hold the empty store to the
/// manager check too, and no first task opens.
#[test]
fn an_empty_store_takes_its_first_task_from_any_session() -> Outcome {
    let desk = Desk::empty()?;
    let task = open(&desk, "developer", PIN)?;
    assert_eq!(task.id, "T-0001");
    assert_eq!(task.role_of(&member("developer")), Some(MANAGER));
    Ok(())
}

/// A pin that is not a full commit, is off origin's main, or is no commit of the clone is refused, and nothing is
/// written. Break: take any text as a `Pin`, and the short pin is refused as an unknown commit instead.
#[test]
fn a_pin_short_off_main_or_unknown_is_refused() -> Outcome {
    let desk = Desk::open()?;
    assert_eq!(
        open(&desk, "manager", "0123456").refused(),
        "a pin is a full 40-character company commit, not \"0123456\""
    );
    assert_eq!(
        open(&desk, "manager", BRANCH).refused(),
        format!("{BRANCH} is not on origin's main; a pin is a merged commit, main's head at intake")
    );
    assert_eq!(
        open(&desk, "manager", UNKNOWN).refused(),
        format!("{UNKNOWN} is not a commit of this repository; a pin is a company commit on main")
    );
    assert_eq!(count(&desk)?, 1);
    Ok(())
}

/// `co plan <new id> intake.md` writes the new task's intake as its manager; its team lead's write is refused. Break:
/// let the team lead write the intake.
#[test]
fn the_manager_writes_the_new_task_s_intake_and_its_team_lead_does_not() -> Outcome {
    let desk = Desk::open()?;
    let task = open(&desk, "manager", PIN)?;
    let intake = "# Intake\n\n- **The owner, 2026-12-18T13:00Z, chat:** \"Postcards in every room.\"\n";
    let rewrite = |text| Rewrite {
        task_id: &task.id,
        file: HandFile::Intake,
        text,
        base: None,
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
        desk.co("team-lead").plan(&rewrite("# Intake\n\nmine")).refused(),
        format!("this belongs to manager; this session is team-lead in {}.", task.id)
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
    let message = |time: &str| -> Outcome<ChatMessage> {
        Ok(ChatMessage::Slack {
            conversation: "T0EXAMPLE/C0TEAM".parse()?,
            time: time.parse()?,
        })
    };
    let chatted = Chatted {
        message: message("1766000002.000100")?,
        thread: message("1766000001.000100")?,
        from: ChatPerson::Slack {
            person: "T0EXAMPLE/U0ADA".parse()?,
        },
    };
    let new = NewTask {
        title: "Postcards",
        repos: &repos(&["Acme/Infra"]),
        pin: &PIN.parse::<Pin>()?,
        chatted: Some(&chatted),
    };
    let opened = desk.co("manager").new_task(&new, &github(), Path::new("main"))?;
    let read = desk.store().load(&opened.id)?;
    assert_eq!(read.chatted.as_ref(), Some(&chatted));
    let bodies: Vec<&Body> = read.events.iter().map(|event| &event.body).collect();
    assert!(
        matches!(
            bodies[..],
            [Body::Created(_), Body::Joined(_), Body::Chatted(_), Body::Pinned(_)]
        ),
        "{bodies:?}"
    );
    let again = desk.co("manager").new_task(&new, &github(), Path::new("main"));
    assert_eq!(
        again.refused(),
        format!("{} is open for that message already.", opened.id)
    );
    Ok(())
}
