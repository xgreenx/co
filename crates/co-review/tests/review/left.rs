//! A session that left the staff writes to no task, whatever task still lists it; the one with its name does.

use std::fs;

use co_core::{
    Assigned,
    DEVELOPER,
    Joined,
    Learned,
    MANAGER,
    SessionRecords,
    TEAM_LEAD,
};
use co_review::{
    company::Took,
    plan::HandFile,
};
use co_store::{
    roster::CLAUDE,
    task::{
        Step,
        Tasks,
    },
};

use crate::{
    fixture::{
        Desk,
        Outcome,
        Refused,
        stuck,
    },
    new::PIN,
};

/// The staffed task, on which `local_before` holds a role beside `local_<heir>`: both were hired as `name`, and
/// `local_<heir>` last.
struct Replaced {
    desk: Desk,
    name: &'static str,
    heir: &'static str,
}

impl Replaced {
    fn open(role: &str, name: &'static str, heir: &'static str) -> Outcome<Replaced> {
        let desk = Desk::open()?;
        desk.write_as(
            "manager",
            Assigned {
                role: role.into(),
                member: "local_before".into(),
                name: name.into(),
                repo: None,
                reviews: String::new(),
            },
        )?;
        desk.hire_as("before", name, role, CLAUDE)?;
        desk.hire_as(heir, name, role, CLAUDE)?;
        Ok(Replaced { desk, name, heir })
    }

    /// What `local_before` reads.
    fn refusal(&self) -> String {
        format!(
            "session local_before left the staff: {} is session local_{} now. Take no company work here.",
            self.name, self.heir
        )
    }
}

/// Each write a team lead makes is refused to the one that left, writing nothing, and taken from the one that has its
/// name. Break: `Company::staff` that refuses nobody, and the old lead moves the task a step on.
#[test]
fn a_team_lead_that_left_writes_nothing_and_the_one_with_its_name_does() -> Outcome {
    let replaced = Replaced::open(TEAM_LEAD, "lead-1", "team-lead")?;
    let desk = &replaced.desk;
    let task = desk.task.as_str();
    let base = desk.held("plan.md")?;
    desk.write_as("developer", stuck("team-lead"))?;
    let events = desk.store().load(task)?.events.len();

    let mut before = desk.co("before");
    let refused = [
        before.step(task, Step::Knowledge, "").refused(),
        before.resolve(&task.parse()?, "B1", "go").refused(),
        before.learned(task, Learned { note: None }).refused(),
        before
            .plan(&desk.rewrite(HandFile::Plan, "# theirs\n", Some(&base)))
            .refused(),
        before.take(&task.parse()?, "A").refused(),
    ];
    assert_eq!(refused, [(); 5].map(|()| replaced.refusal()));
    assert_eq!(desk.store().load(task)?.events.len(), events);
    assert_eq!(desk.held("plan.md")?, base);

    let mut now = desk.co("team-lead");
    now.resolve(&task.parse()?, "B1", "go")?;
    now.plan(&desk.rewrite(HandFile::Plan, "# mine\n", Some(&base)))?;
    assert_eq!(now.step(task, Step::Knowledge, "")?.step(), Step::Knowledge);
    Ok(())
}

/// A plan with one row free for a developer, and one another member works on.
const PLAN: &str = "| row | owner | files | state |\n|---|---|---|---|\n\
| A. the gate | free (developer) | build/co/gate.py | open |\n\
| B. the log | dev-2 | build/co/log.py | open |\n";

/// The conversation of a reviewer that left, taken up by the standing session with its name: it takes a row under its
/// own id, and writes on. Breaks: a `take` that reads the taker through that conversation gives the row to the session
/// that left, and the answer is refused; a `take_refusal` that does refuses the row to the reviewer that left; a
/// `refused_take` that does names no row it could take.
#[test]
fn a_conversation_that_joined_as_a_member_that_left_takes_a_row_as_the_standing_one()
-> Outcome {
    let replaced = Replaced::open(DEVELOPER, "dev-1", "new")?;
    let desk = &replaced.desk;
    let task = desk.task.as_str();
    desk.write_as(
        "manager",
        Assigned {
            role: DEVELOPER.into(),
            member: "local_before".into(),
            name: "old-dev".into(),
            repo: None,
            reviews: "local_developer".into(),
        },
    )?;
    let joined = Joined {
        claude_session: "claude-before".into(),
    };
    desk.write_as("before", joined)?;
    fs::write(desk.path("plan.md"), PLAN)?;

    let mut now = desk.co("new");
    now.session.claude = Some("claude-before".into());
    let refused = now.take(&task.parse()?, "B").refused();
    assert!(
        refused.ends_with(&format!(
            "\nFree for a developer in {task}:\n- co take {task} A: A. the gate"
        )),
        "{refused}"
    );
    let Took { task: taken, .. } = now.take(&task.parse()?, "A")?;
    assert_eq!(
        taken.members.get("local_new").map(String::as_str),
        Some(DEVELOPER)
    );
    assert_eq!(
        taken.names.get("local_new").map(String::as_str),
        Some("dev-1")
    );
    assert!(
        desk.file("plan.md")
            .contains("| A. the gate | dev-1 (took; was free (developer)) |")
    );
    desk.write_as("manager", stuck(DEVELOPER))?;
    now.resolve(&task.parse()?, "B1", "go")?;
    Ok(())
}

/// Break: `new_task` and `handover` that ask the task alone who manages it.
#[test]
fn a_manager_that_left_opens_no_task_and_hands_none_over() -> Outcome {
    let replaced = Replaced::open(MANAGER, "manager", "manager")?;
    let desk = &replaced.desk;
    let records = SessionRecords(desk.outside()?.join("sessions"));
    fs::create_dir_all(&records.0)?;
    let before = "local_before";

    assert_eq!(desk.opens("before", PIN).refused(), replaced.refusal());
    let handed = desk
        .co("before")
        .handover("local_manager", before, &records);
    assert_eq!(handed.refused(), replaced.refusal());
    assert_eq!(desk.store().tasks()?.tasks.len(), 1);

    desk.opens("manager", PIN)?;
    desk.co("manager")
        .handover(before, "local_manager", &records)?;
    assert!(!desk.store().load(&desk.task)?.members.contains_key(before));
    Ok(())
}

/// A task's member the staff never held writes on. Break: refuse whoever is not on the staff.
#[test]
fn a_member_the_staff_never_held_writes_on() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as("manager", stuck(DEVELOPER))?;
    desk.co("developer").resolve(desk.id(), "B1", "go")?;
    assert_eq!(desk.store().load(&desk.task)?.resolutions.len(), 1);
    Ok(())
}
