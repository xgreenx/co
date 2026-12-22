//! test_task.py's Steps and Agreement: `co route` writes a task's route at triage, and `co step` moves it one step
//! along that route; the manager alone closes it, recording each member who still owes a lessons row.

use std::collections::BTreeSet;
use std::fs;

use co_core::{Assigned, Blocker, Decision, Resolved, RouteName, Routed, StepTaken, Verdict};
use co_fixtures::pr;
use co_fixtures::tasks::verdict_of;
use co_store::task::Step;

use crate::fixture::{Desk, Outcome, Refused};

/// The staffed task's members as test_task.py's `POSITIONS` names them: key, then position.
const POSITIONS: [(&str, &str); 5] = [
    ("developer", "developer"),
    ("peer", "developer"),
    ("team-lead", "team-lead"),
    ("security-auditor", "security-auditor"),
    ("architect", "architect"),
];

/// The keys of the triage questions answered yes.
fn yes(keys: &[&str]) -> BTreeSet<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

impl Desk {
    /// `rows` appended to the task's `lessons.md`, each on its own line.
    fn lessons(&self, rows: &[String]) -> Outcome {
        let held = self.file("lessons.md");
        fs::write(
            self.path("lessons.md"),
            format!("{held}{}", rows.iter().map(|r| format!("{r}\n")).collect::<String>()),
        )?;
        Ok(())
    }

    /// A `none` row from the manager and each of the staffed task's members.
    fn everyone_wrote(&self) -> Outcome {
        let mut rows = vec!["| manager | manager | | none | | 2026-11-01 | |".to_owned()];
        rows.extend(POSITIONS.map(|(key, position)| format!("| {position} | dry-{key} | | none | | 2026-11-01 | |")));
        self.lessons(&rows)
    }

    /// `role`'s approve of the task's route.
    pub(crate) fn agree(&self, task_id: &str, role: &str) -> Outcome {
        let route = Verdict {
            subject: "route".into(),
            sha: None,
            ..verdict_of(role, Decision::Approve)
        };
        self.write_to(task_id, role, route)
    }

    /// The rows of `task_id`'s `lessons.md` that read as a `none`, as `role | member`.
    fn nones(&self, task_id: &str) -> Outcome<Vec<String>> {
        let text = fs::read_to_string(self.store().root().join(task_id).join("lessons.md"))?;
        Ok(text
            .lines()
            .filter_map(|line| {
                let cells: Vec<&str> = line.split('|').map(str::trim).collect();
                (cells.len() == 9 && cells[4] == "none").then(|| format!("{} | {}", cells[1], cells[2]))
            })
            .collect())
    }
}

/// test_triage_needs_route.
#[test]
fn triage_needs_a_route() -> Outcome {
    let desk = Desk::open()?;
    let fresh = desk.open_task("Steps")?;
    desk.co("manager").step(&fresh, Step::Triage, "")?;
    assert_eq!(
        desk.co("manager").step(&fresh, Step::Execution, "").refused(),
        format!("{fresh} has no route yet: co route {fresh} --yes <keys>.")
    );
    Ok(())
}

/// test_route_only_at_triage.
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

/// test_no_skipping.
#[test]
fn no_step_is_skipped() -> Outcome {
    let desk = Desk::open()?;
    assert_eq!(
        desk.co("manager").step(&desk.task, Step::Done, "").refused(),
        format!("{} is at execution; the next step is knowledge, not done.", desk.task)
    );
    Ok(())
}

/// test_discovery_route_walks_every_step.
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
        desk.co("manager").step(&fresh, Step::Execution, "").refused(),
        format!("{fresh} is at triage; the next step is discovery, not execution.")
    );
    Ok(())
}

/// test_only_the_manager_closes.
#[test]
fn only_the_manager_closes() -> Outcome {
    let desk = Desk::open()?;
    for step in [Step::Knowledge, Step::Learning] {
        desk.co("team-lead").step(&desk.task, step, "")?;
    }
    assert_eq!(
        desk.co("team-lead").step(&desk.task, Step::Done, "").refused(),
        format!("this belongs to manager; this session is team-lead in {}.", desk.task)
    );
    assert_eq!(desk.co("manager").step(&desk.task, Step::Done, "")?.step(), Step::Done);
    Ok(())
}

/// The close waits for no lessons; it records each member who owes a row and has none, by session.
/// Break: refuse the close while a row is owed, or record no `lessons-owed`, and the close fails or names nobody.
#[test]
fn done_records_each_member_still_owing_a_lessons_row() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as("architect", verdict_of("architect", Decision::Changes))?;
    for step in [Step::Knowledge, Step::Learning] {
        desk.co("manager").step(&desk.task, step, "")?;
    }
    desk.lessons(&[
        concat!(
            "| developer | dry-developer | review found the class late | Audit every sibling site at the first \
             finding. | ",
            pr!(5),
            " | 2026-11-01 | |"
        )
        .to_owned(),
        "| developer | dry-somebody-else | | none | | 2026-11-01 | |".to_owned(),
    ])?;
    let task = desk.co("manager").step(&desk.task, Step::Done, "")?;
    assert_eq!(task.step(), Step::Done);
    let owed = ["manager", "peer", "team-lead", "security-auditor", "architect"].map(|key| format!("local_{key}"));
    assert_eq!(task.lessons_owed, Some(owed.to_vec()));
    assert!(task.left_owing("local_peer") && !task.left_owing("local_developer"));
    Ok(())
}

/// A close with every row in records nobody owing one. Break: record `lessons-owed` with no member, and a reader
/// takes the empty record for a close that owes.
#[test]
fn a_close_with_every_row_in_records_nobody_owing() -> Outcome {
    let desk = Desk::open()?;
    for step in [Step::Knowledge, Step::Learning] {
        desk.co("manager").step(&desk.task, step, "")?;
    }
    desk.everyone_wrote()?;
    let task = desk.co("manager").step(&desk.task, Step::Done, "")?;
    assert_eq!((task.step(), task.lessons_owed), (Step::Done, None));
    Ok(())
}

/// test_the_manager_closes_a_stopped_task_from_any_step_and_none_stands_in_for_members_who_left.
#[test]
fn the_manager_closes_a_stopped_task_from_any_step_and_none_stands_in_for_members_who_left() -> Outcome {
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
        format!("this belongs to manager; this session is team-lead in {}.", desk.task)
    );
    let task = desk
        .co("manager")
        .step(&fresh, Step::Done, "stopped: the owner stopped the pilot")?;
    assert_eq!(
        task.steps.last().map(|s| (s.step, s.note.as_str())),
        Some((Step::Done, "stopped: the owner stopped the pilot"))
    );
    assert_eq!(desk.nones(&fresh)?, ["manager | manager", "developer | dry-gone"]);
    assert_eq!(
        desk.co("manager").step(&fresh, Step::Done, "stopped: again").refused(),
        format!("{fresh} is at done; the next step is none, not done.")
    );
    Ok(())
}

/// test_a_stopped_quiet_task_gets_the_managers_none_alone.
#[test]
fn a_stopped_quiet_task_gets_the_managers_none_alone() -> Outcome {
    let desk = Desk::open()?;
    desk.co("manager")
        .step(&desk.task, Step::Done, "stopped: the owner dropped it")?;
    assert_eq!(desk.nones(&desk.task)?, ["manager | manager"]);
    Ok(())
}

/// test_done_needs_blockers_resolved; a finished task closed early records the rows still owed.
#[test]
fn a_finished_task_closed_early_needs_its_blockers_resolved_and_records_the_rows_owed() -> Outcome {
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
    let task = desk
        .co("manager")
        .step(&desk.task, Step::Done, "finished: PR 9 merged")?;
    assert_eq!(task.step(), Step::Done);
    assert_eq!(task.lessons_owed.map(|owed| owed.len()), Some(6));
    Ok(())
}

/// test_done_refuses_a_credential_in_the_lessons.
#[test]
fn done_refuses_a_credential_in_the_lessons() -> Outcome {
    let desk = Desk::open()?;
    for step in [Step::Knowledge, Step::Learning] {
        desk.co("manager").step(&desk.task, step, "")?;
    }
    desk.everyone_wrote()?;
    desk.lessons(&[format!(
        "| developer | dry-developer | | Use the token ghp_{} | | 2026-11-01 | |",
        "a".repeat(36)
    )])?;
    let refused = desk.co("manager").step(&desk.task, Step::Done, "").refused();
    assert!(
        refused.starts_with(&format!(
            "{} holds a credential (ghp_aa…)",
            desk.path("lessons.md").display()
        )),
        "{refused}"
    );
    Ok(())
}

/// Agreement's test_execution_waits_for_agree_roles.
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
    desk.co("manager").route(&fresh, &yes(&["security", "core"]))?;
    desk.agree(&fresh, "security-auditor")?;
    assert_eq!(
        desk.co("manager").step(&fresh, Step::Execution, "").refused(),
        format!("the route needs agreement from architect: co verdict {fresh} route approve")
    );
    desk.agree(&fresh, "architect")?;
    assert_eq!(
        desk.co("manager").step(&fresh, Step::Execution, "")?.step(),
        Step::Execution
    );
    Ok(())
}

/// test_the_manager_replaces_the_route_co_wrote: a task co routed `auto:` when a PR linked before triage takes the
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
        desk.co("team-lead").route(&fresh, &yes(&["security"])).refused(),
        format!("this belongs to manager; this session is team-lead in {fresh}.")
    );
    let task = desk.co("manager").route(&fresh, &yes(&["security"]))?;
    assert_eq!(
        (task.step(), task.route.map(|r| r.agree), task.route_note.as_str()),
        (Step::Execution, Some(vec!["security-auditor".to_owned()]), "")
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
