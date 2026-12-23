//! test_handover.py: the old manager session leaves each open task the new one manages too, and each closed one whose
//! answer it still owes, which the new one then owes; what it wrote stays its own, and the conversations the
//! owner's words to it are read from stay the task's aliases for it.

use std::fs;

use co_core::company::OWNER;
use co_core::{Assigned, Body, Joined, Learned, LearnedOwed, MANAGER, SessionRecords, StepTaken};
use co_review::company::CompanyError;
use co_store::task::{Step, Tasks};

use crate::fixture::{Desk, Outcome, Refused, member};

const OLD: &str = "local_manager";
const NEW: &str = "local_successor";

/// Python's `Handover.setUp`: the owner assigned the new manager beside the old one by hand; the old
/// manager's first write kept its conversation, and the app's record of its running session is on disk.
struct Moved {
    desk: Desk,
    records: SessionRecords,
}

impl Moved {
    fn open() -> Outcome<Moved> {
        let desk = Desk::open()?;
        desk.write_as(
            "manager",
            Assigned {
                role: MANAGER.into(),
                member: NEW.into(),
                name: "manager".into(),
                repo: None,
                reviews: String::new(),
            },
        )?;
        desk.write_as(
            "manager",
            Joined {
                claude_session: "claude-manager".into(),
            },
        )?;
        let records = SessionRecords(desk.outside()?.join("sessions"));
        fs::create_dir_all(&records.0)?;
        fs::write(
            records.0.join("1.json"),
            r#"{"pid": 1, "hostSessionId": "local_manager", "sessionId": "c-old"}"#,
        )?;
        Ok(Moved { desk, records })
    }

    fn handover(&self, old: &str, new: &str, key: &str) -> Result<Vec<String>, CompanyError> {
        self.desk.co(key).handover(old, new, &self.records)
    }

    fn events(&self) -> Outcome<usize> {
        Ok(self.desk.store().load(&self.desk.task)?.events.len())
    }

    /// The conversations the task's events join, sorted.
    fn joined(&self) -> Outcome<Vec<String>> {
        let task = self.desk.store().load(&self.desk.task)?;
        let mut joined = task
            .events
            .into_iter()
            .filter_map(|event| match event.body {
                Body::Joined(joined) => Some(joined.claude_session),
                _ => None,
            })
            .collect::<Vec<_>>();
        joined.sort();
        Ok(joined)
    }
}

/// test_the_new_session_manages_the_task_and_the_old_one_holds_no_role, and the line it prints.
#[test]
fn the_new_session_manages_the_task_and_the_old_one_holds_no_role() -> Outcome {
    let moved = Moved::open()?;
    let task = &moved.desk.task;
    assert_eq!(
        moved.handover(OLD, NEW, "manager")?,
        [format!(
            "{task}: manager {OLD} -> {NEW}; {OWNER}'s words to {OLD} read from c-old, claude-manager"
        )]
    );
    let task = moved.desk.store().load(task)?;
    let managers = task
        .members
        .iter()
        .filter(|(_, role)| *role == MANAGER)
        .map(|(m, _)| m.as_str());
    assert_eq!(managers.collect::<Vec<_>>(), [NEW]);
    assert_eq!(task.role_of(&member("manager")), None);
    Ok(())
}

/// test_a_closed_task_keeps_its_old_member.
#[test]
fn a_closed_task_keeps_its_old_member() -> Outcome {
    let moved = Moved::open()?;
    let closed = moved.desk.open_task("Closed")?;
    moved.desk.write_to(
        &closed,
        "manager",
        StepTaken {
            step: Step::Done.name().into(),
            note: "stopped: test".into(),
        },
    )?;
    moved.handover(OLD, NEW, "manager")?;
    let members = moved.desk.store().load(&closed)?.members;
    assert_eq!(
        members.into_iter().collect::<Vec<_>>(),
        [(OLD.to_owned(), MANAGER.to_owned())]
    );
    Ok(())
}

/// A closed task whose close left the old manager owing its answer is handed over too, once the owner adds the
/// new session's line, and the new session owes it, while who answered since is asked no more. Break: hand
/// over open tasks alone, and a session that is gone stays asked; copy the whole record, and the developer owes again.
#[test]
fn a_closed_task_the_old_manager_owes_an_answer_on_is_the_new_ones_to_answer() -> Outcome {
    let moved = Moved::open()?;
    let closed = moved.desk.open_task("Owed")?;
    let developer = Assigned {
        role: "developer".into(),
        member: "local_developer".into(),
        name: "dry-developer".into(),
        repo: None,
        reviews: String::new(),
    };
    moved.desk.write_to(&closed, "manager", developer)?;
    let owed = LearnedOwed {
        members: vec![OLD.to_owned(), "local_developer".to_owned()],
    };
    moved.desk.write_to(&closed, "manager", owed)?;
    let done = StepTaken {
        step: Step::Done.name().into(),
        note: "auto: the work is done".into(),
    };
    moved.desk.write_to(&closed, "manager", done)?;
    moved.desk.write_to(&closed, "developer", Learned { note: None })?;
    assert_eq!(
        moved.handover(OLD, NEW, "manager").refused(),
        format!(
            "{NEW} does not manage {closed}: no `co` command makes a manager, so {OWNER} adds its line by hand first \
             (MANAGER.md §2)."
        )
    );
    let assigned = Assigned {
        role: MANAGER.into(),
        member: NEW.into(),
        name: "manager".into(),
        repo: None,
        reviews: String::new(),
    };
    moved.desk.write_to(&closed, "manager", assigned)?;
    assert_eq!(moved.handover(OLD, NEW, "manager")?.len(), 2);
    let task = moved.desk.store().load(&closed)?;
    assert_eq!(
        (task.learned_owed.clone(), task.step()),
        (Some(vec![NEW.to_owned()]), Step::Done)
    );
    Ok(())
}

/// test_a_second_run_changes_nothing.
#[test]
fn a_second_run_changes_nothing() -> Outcome {
    let moved = Moved::open()?;
    moved.handover(OLD, NEW, "manager")?;
    let events = moved.events()?;
    assert_eq!(moved.handover(OLD, NEW, "successor")?, Vec::<String>::new());
    assert_eq!(moved.events()?, events);
    Ok(())
}

/// test_a_handover_others_cannot_run_or_of_a_team_member_or_to_a_non_manager_writes_nothing.
#[test]
fn a_handover_others_cannot_run_or_of_a_team_member_or_to_a_non_manager_writes_nothing() -> Outcome {
    let moved = Moved::open()?;
    let task = moved.desk.task.clone();
    for (old, new, key, refusal) in [
        (
            OLD,
            OLD,
            "manager",
            format!("a handover moves the manager to another session; both are {OLD}."),
        ),
        (
            "local_developer",
            NEW,
            "developer",
            format!(
                "local_developer is developer in {task}, which this session does not manage: its manager runs the \
                 handover."
            ),
        ),
        (
            "local_developer",
            "local_newdev",
            "manager",
            format!(
                "local_developer is developer in {task}: a handover moves the manager; a team member's work stays \
                 with its session."
            ),
        ),
        (
            OLD,
            "local_architect",
            "manager",
            format!(
                "local_architect does not manage {task}: no `co` command makes a manager, so {OWNER} adds its line by \
                 hand first (MANAGER.md §2)."
            ),
        ),
        (
            OLD,
            "local_stranger",
            "manager",
            format!(
                "local_stranger does not manage {task}: no `co` command makes a manager, so {OWNER} adds its line by \
                 hand first (MANAGER.md §2)."
            ),
        ),
    ] {
        let events = moved.events()?;
        assert_eq!(moved.handover(old, new, key).refused(), refusal);
        assert_eq!(moved.events()?, events, "{refusal}");
    }
    Ok(())
}

/// test_the_old_manager_s_conversations_stay_its_aliases_after_its_record_goes.
#[test]
fn the_old_managers_conversations_stay_its_aliases_after_its_record_goes() -> Outcome {
    let moved = Moved::open()?;
    moved.handover(OLD, NEW, "manager")?;
    fs::remove_file(moved.records.0.join("1.json"))?;
    let aliases = moved.desk.store().load(&moved.desk.task)?.aliases;
    let mut kept = aliases.into_iter().collect::<Vec<_>>();
    kept.sort();
    assert_eq!(
        kept,
        [
            ("c-old".to_owned(), OLD.to_owned()),
            ("claude-manager".to_owned(), OLD.to_owned())
        ]
    );
    Ok(())
}

/// test_a_handover_of_an_ended_session_keeps_the_conversation_it_wrote_from.
#[test]
fn a_handover_of_an_ended_session_keeps_the_conversation_it_wrote_from() -> Outcome {
    let moved = Moved::open()?;
    fs::remove_file(moved.records.0.join("1.json"))?;
    let task = &moved.desk.task;
    assert_eq!(
        moved.handover(OLD, NEW, "manager")?,
        [format!(
            "{task}: manager {OLD} -> {NEW}; {OWNER}'s words to {OLD} read from claude-manager"
        )]
    );
    Ok(())
}

/// test_a_handover_of_a_manager_that_never_wrote_runs_and_says_none_was_recorded.
#[test]
fn a_handover_of_a_manager_that_never_wrote_runs_and_says_none_was_recorded() -> Outcome {
    let moved = Moved::open()?;
    let third = "local_third";
    moved.desk.write_as(
        "manager",
        Assigned {
            role: MANAGER.into(),
            member: third.into(),
            name: "manager".into(),
            repo: None,
            reviews: String::new(),
        },
    )?;
    let task = &moved.desk.task;
    assert_eq!(
        moved.handover(NEW, third, "manager")?,
        [format!(
            "{task}: manager {NEW} -> {third}; {OWNER}'s words to {NEW} read from no conversation: none was recorded, \
             so a veto typed only there is not read"
        )]
    );
    Ok(())
}

/// A manager that never wrote to the task, and whose session was cleared since the owner typed to it: both its
/// conversations become the task's aliases of it. Break: `conversations_of` that reads the conversation a record runs
/// alone.
#[test]
fn a_handover_keeps_the_conversations_the_old_manager_ran_before() -> Outcome {
    let moved = Moved::open()?;
    let third = "local_third";
    moved.desk.write_as(
        "manager",
        Assigned {
            role: MANAGER.into(),
            member: third.into(),
            name: "manager".into(),
            repo: None,
            reviews: String::new(),
        },
    )?;
    fs::write(
        moved.records.0.join("2.json"),
        r#"{"pid": 2, "hostSessionId": "local_successor", "sessionId": "c-now", "formerNames": [{"sessionId": "c-before"}]}"#,
    )?;
    let task = &moved.desk.task;
    assert_eq!(
        moved.handover(NEW, third, "manager")?,
        [format!(
            "{task}: manager {NEW} -> {third}; {OWNER}'s words to {NEW} read from c-before, c-now"
        )]
    );
    let aliases = moved.desk.store().load(task)?.aliases;
    let of_the_old = aliases.iter().filter(|(_, member)| *member == NEW);
    let mut of_the_old: Vec<&str> = of_the_old.map(|(claude, _)| claude.as_str()).collect();
    of_the_old.sort_unstable();
    assert_eq!(of_the_old, ["c-before", "c-now"]);
    Ok(())
}

/// test_a_conversation_already_joined_is_not_recorded_twice.
#[test]
fn a_conversation_already_joined_is_not_recorded_twice() -> Outcome {
    let moved = Moved::open()?;
    fs::write(
        moved.records.0.join("2.json"),
        r#"{"pid": 2, "hostSessionId": "local_manager", "sessionId": "claude-manager"}"#,
    )?;
    moved.handover(OLD, NEW, "manager")?;
    assert_eq!(moved.joined()?, ["c-old", "claude-manager"]);
    Ok(())
}

/// test_a_manager_s_conversation_is_kept_from_its_first_write_to_the_task: the new manager's unassign of the old one
/// keeps its own conversation first, and the old manager's conversations stay the old one's. Breaks: drop the keep,
/// and the task holds no alias for the new manager; join the old conversations as the caller.
#[test]
fn a_managers_first_write_keeps_its_conversation() -> Outcome {
    let moved = Moved::open()?;
    moved.handover(OLD, NEW, "successor")?;
    assert_eq!(moved.joined()?, ["c-old", "claude-manager", "claude-successor"]);
    let task = moved.desk.store().load(&moved.desk.task)?;
    assert_eq!(task.aliases.get("claude-successor").map(String::as_str), Some(NEW));
    assert_eq!(
        task.aliases.get("c-old").map(String::as_str),
        Some(OLD),
        "the old one's, not the caller's"
    );
    Ok(())
}
