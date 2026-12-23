//! test_task.py's Blockers cases and its credential check on blocks: whom a blocker goes to, who answers it, and the
//! text both carry.

use co_core::company::OWNER_WORD;
use co_review::block::Block;
use co_store::task::Tasks;

use crate::fixture::{Desk, Outcome, Refused, STUCK};

/// A fake GitHub token, built here so no credential-shaped literal sits in the source.
fn token() -> String {
    format!("token ghp_{}", "a".repeat(36))
}

/// test_addressee_follows_chain_and_topic: a blocker goes up its role's chain, or to a named topic's owner, and an
/// unknown topic is refused; it keeps the question, options and recommendation as asked. Break: always escalate by
/// role, and the design blocker goes to the team lead.
#[test]
fn a_blocker_goes_up_its_roles_chain_or_to_its_topics_owner() -> Outcome {
    let desk = Desk::open()?;
    for (key, topic, id, to) in [
        ("developer", None, "B1", "team-lead"),
        ("developer", Some("design"), "B2", "architect"),
        ("manager", None, "B3", OWNER_WORD),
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
    assert_eq!(desk.store().load(&desk.task)?.blockers.len(), 3);
    Ok(())
}

/// test_unknown_blocker, and a blocker answered once is answered: a second answer is refused. Break: drop the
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

/// test_only_addressee_or_manager_resolves: the role a blocker is addressed to answers it, or the manager, and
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

/// test_block_and_resolve_text_is_checked_for_credentials: a credential in a blocker's question, options or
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
