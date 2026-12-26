//! `co block` and `co resolve`: a question that holds its task.

use super::*;

/// Breaks: ask the question without `blocks`; take an `--option` as an answer; write the blocker where no daemon runs.
#[test]
fn a_blocker_is_a_question_that_holds_its_task() {
    let case = Case::new();
    let args = ["block", &case.task, "stuck", "--why", "The oven is cold."];
    let ran = case.co(
        "developer",
        &[&args[..], &["--option", "wait"]].concat(),
        "",
    );
    assert_eq!(ran.code, Some(2));
    assert!(
        ran.err.contains("--choice \"yes: ") && ran.err.contains("--why"),
        "{}",
        ran.err
    );
    let ran = case.co("developer", &args, "");
    assert_eq!((ran.code, ran.out.as_str()), (Some(1), ""), "{}", ran.err);

    let placed = Placed {
        id: "Q-0001".parse().expect("a question"),
        to: "team-lead".to_owned(),
        members: vec!["dry-team-lead".parse().expect("a name")],
        item: None,
    };
    let stand_in = StandIn {
        home: case.home.path(),
        tasks: case.folder.root(),
    };
    stand_in.serve(move |asked: Request<Asking>| {
        let ask = asked.ask;
        match asked.route == AskRoute::NAME && ask.blocks && ask.what == "stuck" {
            true => Answer::of(&placed),
            false => Answer::refused("no blocker"),
        }
    });
    let ran = case.co("developer", &args, "");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    assert!(ran.out.starts_with("Q-0001 "), "{}", ran.out);
    let task = case.folder.store().load(&case.task).expect("the task");
    assert!(task.blockers.is_empty());
}

/// Break: check the queue for the answer to a blocker, and it does not run while the daemon is down.
#[test]
fn the_answer_to_a_blocker_runs_with_no_daemon() {
    let case = Case::new();
    let blocker = Blocker {
        id: "B1".to_owned(),
        role: "developer".to_owned(),
        what: "stuck".to_owned(),
        to: "team-lead".to_owned(),
        options: Vec::new(),
        recommend: "go".to_owned(),
        details: None,
    };
    case.folder
        .append(
            &case.task,
            &session("local_developer"),
            blocker.into(),
            None,
        )
        .expect("a blocker");
    let ran = case.co("team-lead", &["resolve", &case.task, "B1", "go"], "");
    assert_eq!(
        (ran.code, ran.out.as_str(), ran.err.as_str()),
        (Some(0), "", "")
    );
    let task = case.folder.store().load(&case.task).expect("the task");
    assert_eq!(task.resolutions.len(), 1);
    let ran = case.co("team-lead", &["resolve", &case.task, "B1", "again"], "");
    assert_eq!(ran.code, Some(1));
    assert_eq!(
        ran.err,
        format!("co: no open blocker B1 in {}.\n", case.task)
    );
}
