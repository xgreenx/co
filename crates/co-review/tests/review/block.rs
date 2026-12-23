//! `co block` and `co resolve`: whom a blocker goes to, who answers it, and the
//! text both carry.

use co_core::company::OWNER_WORD;
use co_core::details::Draft;
use co_core::{LONGEST_TEXT, TaskId};
use co_review::block::Block;
use co_store::task::Tasks;

use crate::fixture::{Desk, Outcome, Refused, STUCK};

/// A fake GitHub token, built here so no credential-shaped literal sits in the source.
fn token() -> String {
    format!("token ghp_{}", "a".repeat(36))
}

/// A blocker goes up its role's chain, or to a named topic's owner, and an
/// unknown topic is refused; it keeps the question, options and recommendation as asked. Break: always escalate by
/// role, and the design blocker goes to the team lead.
#[test]
fn a_blocker_goes_up_its_roles_chain_or_to_its_topics_owner() -> Outcome {
    let desk = Desk::open()?;
    for (key, topic, id, to) in [
        ("developer", None, "B1", "team-lead"),
        ("developer", Some("design"), "B2", "architect"),
    ] {
        let options = ["lock the store".to_owned(), "wait".to_owned()];
        let block = Block {
            options: &options,
            topic,
            ..STUCK
        };
        let task = desk.co(key).block(&desk.task, &block)?;
        let blocker = &task.blockers.get(id).ok_or(id)?.body;
        assert_eq!((blocker.role.as_str(), blocker.to.as_str()), (key, to), "{id}");
        let asked = (
            blocker.what.as_str(),
            blocker.options.as_slice(),
            blocker.recommend.as_str(),
        );
        assert_eq!(asked, ("stuck", options.as_slice(), "wait"), "{id}");
    }
    let nowhere = Block {
        topic: Some("nope"),
        ..STUCK
    };
    let refusal = desk.co("developer").block(&desk.task, &nowhere).refused();
    assert!(refusal.contains("no escalation topic \"nope\""), "{refusal}");
    assert_eq!(desk.store().load(&desk.task)?.blockers.len(), 2);
    Ok(())
}

/// The owner reads a blocker whole, each answer with what follows it, and a role reads it as before. Break: record a
/// blocker to the owner whose details are missing or whose question is too long or of two lines, or keep the options
/// given in place of the choices.
#[test]
fn a_blocker_to_the_owner_carries_all_it_takes_to_decide() -> Outcome {
    let desk = Desk::open()?;
    let refusal = desk.co("manager").block(&desk.task, &STUCK).refused();
    let missing = "--step, --why, --act, --because, --choice, --takes, --by, --undo";
    assert!(refusal.contains(missing) && !refusal.contains("--task"), "{refusal}");

    let whole = Draft {
        step: Some("Drawn.".to_owned()),
        why: Some("The printer waits.".to_owned()),
        act: Some(vec!["Open it.".to_owned()]),
        because: Some("It is cheaper.".to_owned()),
        choices: Some(vec!["go: it prints".parse()?, "wait: it stands".parse()?]),
        takes: Some("one press".to_owned()),
        by: Some("no hurry".to_owned()),
        undo: Some("Until it prints.".to_owned()),
        ..Draft::default()
    };
    let block = |details| Block {
        details: Some(details),
        ..STUCK
    };
    let nobody = Draft {
        holds: Some(vec!["nobody".parse()?]),
        ..whole.clone()
    };
    let refusal = desk.co("manager").block(&desk.task, &block(&nobody)).refused();
    assert!(refusal.contains("nobody"), "{refusal}");
    let secret = Draft {
        why: Some(token()),
        ..whole.clone()
    };
    let refusal = desk.co("manager").block(&desk.task, &block(&secret)).refused();
    assert!(refusal.contains("holds a credential"), "{refusal}");
    let long = "a".repeat(LONGEST_TEXT + 1);
    let listed = "Which menu?\n5. Merge the menu. Recommended: yes.";
    for (what, said) in [(long.as_str(), "say it shorter"), (listed, "one line")] {
        let unread = Block { what, ..block(&whole) };
        let refusal = desk.co("manager").block(&desk.task, &unread).refused();
        assert!(refusal.contains(said), "{refusal}");
    }
    let refusal = desk.co("developer").block(&desk.task, &block(&whole)).refused();
    assert!(refusal.contains("goes to team-lead"), "{refusal}");
    assert!(desk.store().load(&desk.task)?.blockers.is_empty());

    desk.co("manager").block(&desk.task, &block(&whole))?;
    let task = desk.store().load(&desk.task)?;
    let blocker = &task.blockers.get("B1").ok_or("no B1")?.body;
    assert_eq!(
        (blocker.to.as_str(), blocker.options.join(" ")),
        (OWNER_WORD, "go wait".to_owned())
    );
    let details = blocker.details.as_ref().ok_or("no details")?;
    assert_eq!(details.task.as_ref().map(TaskId::as_str), Some(desk.task.as_str()));
    assert_eq!(details.why, "The printer waits.");
    Ok(())
}

/// Unknown blocker, and a blocker answered once is answered: a second answer is refused. Break: drop the
/// resolutions test, and B1 takes a second answer.
#[test]
fn an_unknown_or_answered_blocker_is_refused() -> Outcome {
    let desk = Desk::open()?;
    let refusal = desk.co("manager").resolve(&desk.task, "B9", "x").refused();
    assert_eq!(refusal, format!("no open blocker B9 in {}.", desk.task));
    desk.co("developer").block(&desk.task, &STUCK)?;
    desk.co("manager").resolve(&desk.task, "B1", "go")?;
    let refusal = desk.co("manager").resolve(&desk.task, "B1", "again").refused();
    assert_eq!(refusal, format!("no open blocker B1 in {}.", desk.task));
    assert_eq!(desk.store().load(&desk.task)?.resolutions.len(), 1);
    Ok(())
}

/// The role a blocker is addressed to answers it, or the manager, and
/// `status.md` shows the answer. Break: let any member answer, and the peer's answer is recorded.
#[test]
fn only_the_addressee_or_the_manager_answers_a_blocker() -> Outcome {
    for answerer in ["team-lead", "manager"] {
        let desk = Desk::open()?;
        desk.co("developer").block(&desk.task, &STUCK)?;
        let refusal = desk.co("peer").resolve(&desk.task, "B1", "go").refused();
        assert!(
            refusal.starts_with("B1 is addressed to team-lead; this session is "),
            "{refusal}"
        );
        desk.co(answerer).resolve(&desk.task, "B1", "go")?;
        assert!(desk.store().load(&desk.task)?.open_blockers().is_empty(), "{answerer}");
        let status = desk.file("status.md");
        let row = "|---|---|---|---|---|---|---|\n| B1 | developer | team-lead | stuck |  | wait | go |";
        assert!(status.contains(row), "{status}");
    }
    Ok(())
}

/// A credential in a blocker's question, options or
/// recommendation, or in its answer, is refused and nothing is written. Break: check only the question, and the token
/// in the options is written.
#[test]
fn a_credential_in_a_blocker_or_its_answer_is_refused() -> Outcome {
    let desk = Desk::open()?;
    let token = token();
    let cases: [(&str, &[String], &str); 3] = [
        (&token, &[], "rotate"),
        ("stuck", std::slice::from_ref(&token), "rotate"),
        ("stuck", &[], &token),
    ];
    for (what, options, recommend) in cases {
        let block = Block {
            what,
            options,
            recommend,
            topic: None,
            details: None,
        };
        let refusal = desk.co("developer").block(&desk.task, &block).refused();
        assert!(refusal.contains("holds a credential"), "{refusal}");
    }
    assert!(desk.store().load(&desk.task)?.blockers.is_empty());
    desk.co("developer").block(&desk.task, &STUCK)?;
    let answer = format!("use AKIA{}", "B".repeat(16));
    let refusal = desk.co("team-lead").resolve(&desk.task, "B1", &answer).refused();
    assert!(refusal.contains("holds a credential"), "{refusal}");
    assert!(desk.store().load(&desk.task)?.resolutions.is_empty());
    Ok(())
}

/// A session that holds no role in the task neither blocks nor answers. Break: drop the member check of `block`, and
/// the stranger's blocker is written.
#[test]
fn a_session_outside_the_task_neither_blocks_nor_answers() -> Outcome {
    let desk = Desk::open()?;
    let refusal = desk.co("board").block(&desk.task, &STUCK).refused();
    assert!(refusal.contains("is not a member of"), "{refusal}");
    desk.co("developer").block(&desk.task, &STUCK)?;
    let refusal = desk.co("board").resolve(&desk.task, "B1", "go").refused();
    assert!(refusal.contains("is not a member of"), "{refusal}");
    let task = desk.store().load(&desk.task)?;
    assert_eq!((task.blockers.len(), task.resolutions.len()), (1, 0));
    Ok(())
}
