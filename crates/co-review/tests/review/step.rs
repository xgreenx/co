//! `co route` writes a task's route at triage, and `co step` moves it one step
//! along that route; the manager alone closes it, recording each member who has not said what it learned.

use std::collections::BTreeSet;

use co_core::{
    Assigned,
    Blocker,
    Decision,
    Learned,
    Resolved,
    RouteName,
    Routed,
    StepTaken,
    Subject,
    Verdict,
};
use co_fixtures::tasks::verdict_of;
use co_store::{
    raised::Stands,
    task::{
        Step,
        Tasks,
    },
};

use crate::fixture::{
    Desk,
    HOLDS_TOKEN,
    LATER,
    Outcome,
    Refused,
    question,
    token,
    unanswered,
};

/// The keys of the triage questions answered yes.
fn yes(keys: &[&str]) -> BTreeSet<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

impl Desk {
    /// `role`'s approve of the task's route.
    pub(crate) fn agree(&self, task_id: &str, role: &str) -> Outcome {
        let route = Verdict {
            subject: Subject::Route.into(),
            sha: None,
            ..verdict_of(role, Decision::Approve)
        };
        self.write_to(task_id, role, route)
    }
}

/// A step whose note holds a credential is not taken. Break: drop the check of the note.
#[test]
fn a_note_that_holds_a_credential_takes_no_step() -> Outcome {
    let desk = Desk::open()?;
    let fresh = desk.open_task("Steps")?;
    let note = format!("read with {}", token());
    let taken = desk.co("manager").step(&fresh, Step::Triage, &note);
    assert_eq!(taken.refused(), HOLDS_TOKEN);
    assert_eq!(desk.store().load(&fresh)?.step(), Step::Intake);
    Ok(())
}

/// Triage needs route.
#[test]
fn triage_needs_a_route() -> Outcome {
    let desk = Desk::open()?;
    let fresh = desk.open_task("Steps")?;
    desk.co("manager").step(&fresh, Step::Triage, "")?;
    assert_eq!(
        desk.co("manager")
            .step(&fresh, Step::Execution, "")
            .refused(),
        format!("{fresh} has no route yet: co route {fresh} --yes <keys>.")
    );
    Ok(())
}

/// Route only at triage.
#[test]
fn the_route_is_written_only_at_triage() -> Outcome {
    let desk = Desk::open()?;
    let fresh = desk.open_task("Steps")?;
    assert_eq!(
        desk.co("manager").route(&fresh, &yes(&[])).refused(),
        format!(
            "{fresh} is at intake; the route is written at triage (co step {fresh} triage), or replaces co's own \
             `auto:` route before learning."
        )
    );
    Ok(())
}

/// No skipping.
#[test]
fn no_step_is_skipped() -> Outcome {
    let desk = Desk::open()?;
    assert_eq!(
        desk.co("manager")
            .step(&desk.task, Step::Done, "")
            .refused(),
        format!(
            "{} is at execution; the next step is knowledge, not done.",
            desk.task
        )
    );
    Ok(())
}

/// Discovery route walks every step.
#[test]
fn the_discovery_route_walks_every_step() -> Outcome {
    let desk = Desk::open()?;
    let fresh = desk.open_task("Steps")?;
    desk.co("manager").step(&fresh, Step::Triage, "")?;
    assert_eq!(
        desk.co("manager")
            .route(&fresh, &yes(&["multi-repo"]))?
            .route
            .map(|r| r.name),
        Some(RouteName::Discovery)
    );
    assert_eq!(
        desk.co("manager")
            .step(&fresh, Step::Execution, "")
            .refused(),
        format!("{fresh} is at triage; the next step is discovery, not execution.")
    );
    Ok(())
}

/// Only the manager closes.
#[test]
fn only_the_manager_closes() -> Outcome {
    let desk = Desk::open()?;
    for step in [Step::Knowledge, Step::Learning] {
        desk.co("team-lead").step(&desk.task, step, "")?;
    }
    assert_eq!(
        desk.co("team-lead")
            .step(&desk.task, Step::Done, "")
            .refused(),
        format!(
            "this belongs to manager; this session is team-lead in {}.",
            desk.task
        )
    );
    assert_eq!(
        desk.co("manager").step(&desk.task, Step::Done, "")?.step(),
        Step::Done
    );
    Ok(())
}

/// The close waits for nobody's answer; it records each member who has not said what it learned, by session. A quiet
/// task owes its manager's alone, and one with every answer in names nobody. Break: record no `learned-owed`, and the
/// close names nobody; count a member who answered, and it is asked twice.
#[test]
fn done_records_each_member_who_has_not_said_what_it_learned() -> Outcome {
    for (sent_back, said, owed) in [
        (
            true,
            &["developer"][..],
            &[
                "manager",
                "peer",
                "team-lead",
                "security-auditor",
                "architect",
            ][..],
        ),
        (false, &[], &["manager"]),
        (false, &["manager"], &[]),
    ] {
        let desk = Desk::open()?;
        if sent_back {
            desk.write_as("architect", verdict_of("architect", Decision::Changes))?;
        }
        for step in [Step::Knowledge, Step::Learning] {
            desk.co("manager").step(&desk.task, step, "")?;
        }
        for key in said {
            desk.co(key).learned(&desk.task, Learned { note: None })?;
        }
        let task = desk.co("manager").step(&desk.task, Step::Done, "")?;
        let owed: Vec<String> = owed.iter().map(|key| format!("local_{key}")).collect();
        assert_eq!(task.step(), Step::Done);
        assert_eq!(
            task.learned_owed,
            (!owed.is_empty()).then_some(owed),
            "{said:?}"
        );
    }
    Ok(())
}

/// The manager closes a stopped task from any step. Break: record who owes an answer on a `stopped:` close too, and
/// a member who left is asked.
#[test]
fn the_manager_closes_a_stopped_task_from_any_step_and_nobody_is_asked() -> Outcome {
    let desk = Desk::open()?;
    let fresh = desk.open_task("Steps")?;
    desk.write_to(
        &fresh,
        "manager",
        Assigned {
            role: "developer".into(),
            member: "local_gone".into(),
            name: "dry-gone".into(),
            repo: None,
            reviews: String::new(),
        },
    )?;
    for note in ["", "merged"] {
        assert_eq!(
            desk.co("manager").step(&fresh, Step::Done, note).refused(),
            format!("{fresh} is at intake; the next step is triage, not done."),
            "{note}"
        );
    }
    assert_eq!(
        desk.co("team-lead")
            .step(&desk.task, Step::Done, "stopped: the owner")
            .refused(),
        format!(
            "this belongs to manager; this session is team-lead in {}.",
            desk.task
        )
    );
    let task = desk.co("manager").step(
        &fresh,
        Step::Done,
        "stopped: the owner stopped the pilot",
    )?;
    assert_eq!(
        task.steps.last().map(|s| (s.step, s.note.as_str())),
        Some((Step::Done, "stopped: the owner stopped the pilot"))
    );
    assert_eq!(task.learned_owed, None);
    assert_eq!(
        desk.co("manager")
            .step(&fresh, Step::Done, "stopped: again")
            .refused(),
        format!("{fresh} is at done; the next step is none, not done.")
    );
    Ok(())
}

/// Done needs its blockers resolved; a finished task closed early records who has not said what it learned.
#[test]
fn a_finished_task_closed_early_needs_its_blockers_resolved_and_records_who_owes_an_answer()
-> Outcome {
    let desk = Desk::open()?;
    desk.write_as(
        "developer",
        Blocker {
            id: "B1".into(),
            role: "developer".into(),
            what: "Which lock?".into(),
            to: "team-lead".into(),
            options: Vec::new(),
            recommend: String::new(),
            details: None,
        },
    )?;
    assert_eq!(
        desk.co("manager")
            .step(&desk.task, Step::Done, "stopped: the owner")
            .refused(),
        "open blockers: B1"
    );
    desk.write_as(
        "manager",
        Resolved {
            blocker: "B1".into(),
            decision: "none needed".into(),
        },
    )?;
    let task =
        desk.co("manager")
            .step(&desk.task, Step::Done, "finished: PR 9 merged")?;
    assert_eq!(task.step(), Step::Done);
    assert_eq!(task.learned_owed.map(|owed| owed.len()), Some(6));
    Ok(())
}

/// Execution waits for the roles that agree.
#[test]
fn execution_waits_for_the_roles_the_route_asks_to_agree() -> Outcome {
    let desk = Desk::open()?;
    let fresh = desk.open_task("Agree")?;
    for role in ["security-auditor", "architect"] {
        desk.write_to(
            &fresh,
            "manager",
            Assigned {
                role: role.into(),
                member: format!("local_{role}"),
                name: role.into(),
                repo: None,
                reviews: String::new(),
            },
        )?;
    }
    desk.co("manager").step(&fresh, Step::Triage, "")?;
    desk.co("manager")
        .route(&fresh, &yes(&["security", "core"]))?;
    desk.agree(&fresh, "security-auditor")?;
    assert_eq!(
        desk.co("manager")
            .step(&fresh, Step::Execution, "")
            .refused(),
        format!(
            "the route needs agreement from architect: co verdict {fresh} route approve"
        )
    );
    desk.agree(&fresh, "architect")?;
    assert_eq!(
        desk.co("manager").step(&fresh, Step::Execution, "")?.step(),
        Step::Execution
    );
    Ok(())
}

/// A task co routed `auto:` when a PR linked before triage takes the
/// manager's route at execution, which keeps the step and is then the manager's own; a second route is refused.
#[test]
fn the_manager_replaces_the_route_co_wrote_before_learning_once() -> Outcome {
    let desk = Desk::open()?;
    let fresh = desk.open_task("Auto")?;
    desk.write_to(
        &fresh,
        "manager",
        Assigned {
            role: "team-lead".into(),
            member: "local_team-lead".into(),
            name: "dry-team-lead".into(),
            repo: None,
            reviews: String::new(),
        },
    )?;
    let linked = "auto: https://github.com/o/r/pull/9 linked";
    desk.write_to(
        &fresh,
        "manager",
        Routed {
            route: RouteName::Direct,
            answers: Default::default(),
            agree: Vec::new(),
            note: linked.into(),
        },
    )?;
    for step in [Step::Triage, Step::Execution] {
        desk.write_to(
            &fresh,
            "manager",
            StepTaken {
                step: step.name().into(),
                note: linked.into(),
            },
        )?;
    }
    assert_eq!(
        desk.co("team-lead")
            .route(&fresh, &yes(&["security"]))
            .refused(),
        format!("this belongs to manager; this session is team-lead in {fresh}.")
    );
    let task = desk.co("manager").route(&fresh, &yes(&["security"]))?;
    assert_eq!(
        (
            task.step(),
            task.route.map(|r| r.agree),
            task.route_note.as_str()
        ),
        (
            Step::Execution,
            Some(vec!["security-auditor".to_owned()]),
            ""
        )
    );
    assert_eq!(
        desk.co("manager").route(&fresh, &yes(&[])).refused(),
        format!(
            "{fresh} is at execution; the route is written at triage (co step {fresh} triage), or replaces co's own \
             `auto:` route before learning."
        )
    );
    Ok(())
}

/// Break: take the task to done with a question open, or with nobody to tell whether one is; or count one that ended.
#[test]
fn a_task_with_an_open_question_does_not_close() -> Outcome {
    let desk = Desk::open()?;
    let close = || {
        desk.co("manager").step(
            &desk.task,
            Step::Done,
            "stopped: the owner stopped the pilot",
        )
    };
    let ended = question("Q-0006", Stands::Ended(LATER.parse()?))?;
    let open = question("Q-0007", unanswered())?;
    desk.questions.0.replace(Some(vec![ended.clone(), open]));
    assert_eq!(close().refused(), "open questions: Q-0007");
    desk.questions.0.replace(None);
    let untold = close().refused();
    assert!(
        untold.contains("nobody tells the open questions"),
        "{untold}"
    );
    desk.questions.0.replace(Some(vec![ended]));
    assert_eq!(close()?.step(), Step::Done);
    Ok(())
}
