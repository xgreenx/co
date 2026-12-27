//! `co resolve`: who answers a blocker of a task's own log, and the text of the answer.

use co_store::task::Tasks;

use crate::fixture::{
    Desk,
    Outcome,
    Refused,
    stuck,
};

/// Unknown blocker, and a blocker answered once is answered: a second answer is refused, and so is a question,
/// which `co answer` ends. Break: drop the resolutions test, and B1 takes a second answer.
#[test]
fn an_unknown_or_answered_blocker_is_refused() -> Outcome {
    let desk = Desk::open()?;
    let refusal = desk.co("manager").resolve(desk.id(), "B9", "x").refused();
    assert_eq!(refusal, format!("no open blocker B9 in {}.", desk.task));
    let refusal = desk
        .co("manager")
        .resolve(desk.id(), "Q-0001", "x")
        .refused();
    assert_eq!(
        refusal,
        "Q-0001 is a question: `co answer Q-0001 \"<answer>\"` ends it."
    );
    desk.write_as("developer", stuck("team-lead"))?;
    desk.co("manager").resolve(desk.id(), "B1", "go")?;
    let refusal = desk
        .co("manager")
        .resolve(desk.id(), "B1", "again")
        .refused();
    assert_eq!(refusal, format!("no open blocker B1 in {}.", desk.task));
    assert_eq!(desk.store().load(&desk.task)?.resolutions.len(), 1);
    Ok(())
}

/// The role a blocker is addressed to answers it, or the manager. Break: let any member answer, and the peer's answer is recorded.
#[test]
fn only_the_addressee_or_the_manager_answers_a_blocker() -> Outcome {
    for answerer in ["team-lead", "manager"] {
        let desk = Desk::open()?;
        desk.write_as("developer", stuck("team-lead"))?;
        let refusal = desk.co("peer").resolve(desk.id(), "B1", "go").refused();
        assert!(
            refusal.starts_with("B1 is addressed to team-lead; this session is "),
            "{refusal}"
        );
        desk.co(answerer).resolve(desk.id(), "B1", "go")?;
        assert!(
            desk.store().load(&desk.task)?.open_blockers().is_empty(),
            "{answerer}"
        );
    }
    Ok(())
}

/// Break: check no answer, and the token is written.
#[test]
fn a_credential_in_an_answer_is_refused() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as("developer", stuck("team-lead"))?;
    let answer = format!("use AKIA{}", "B".repeat(16));
    let refusal = desk
        .co("team-lead")
        .resolve(desk.id(), "B1", &answer)
        .refused();
    assert!(refusal.contains("holds a credential"), "{refusal}");
    assert!(desk.store().load(&desk.task)?.resolutions.is_empty());
    Ok(())
}

/// Break: drop the member check, and the stranger's answer is written.
#[test]
fn a_session_outside_the_task_answers_nothing() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as("developer", stuck("team-lead"))?;
    let refusal = desk.co("board").resolve(desk.id(), "B1", "go").refused();
    assert!(refusal.contains("is not a member of"), "{refusal}");
    let task = desk.store().load(&desk.task)?;
    assert_eq!((task.blockers.len(), task.resolutions.len()), (1, 0));
    Ok(())
}
