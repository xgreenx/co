//! test_task.py's and test_write.py's cases of `co lessons`: each member's rows go to the task's `lessons.md` under its
//! position and name, scanned for credentials, on an open task or a closed one; the manager writes a subagent's under
//! the subagent's position; a row the table holds is not written again.

use std::fs;

use co_core::Assigned;
use co_ledger::lessons::{Lesson, Table};
use co_store::task::{Step, Tasks};
use jiff::civil::Date;

use crate::fixture::{Desk, Outcome, Refused};

impl Desk {
    /// The rows of the task's `lessons.md`.
    pub(crate) fn rows(&self) -> Vec<Lesson> {
        Table::from(self.file("lessons.md").as_str()).lessons().to_vec()
    }
}

/// A row's cells but its date and curator, and whether its date reads as a day.
fn said(row: &Lesson) -> (&str, &str, &str, &str, &str, bool) {
    (
        &row.role,
        &row.member,
        &row.trigger,
        &row.lesson,
        &row.evidence,
        row.date.parse::<Date>().is_ok(),
    )
}

/// test_co_lessons_writes_each_members_rows_attributed_and_scanned: a member's row names its position and name, the
/// manager's `none` names the manager, and a line with a credential or of the wrong shape is refused with nothing
/// written. Break: write each row under the session's id, and the developer's row names `local_developer`.
#[test]
fn each_members_rows_are_written_attributed_and_scanned() -> Outcome {
    let desk = Desk::open()?;
    let written =
        desk.co("developer")
            .lessons(&desk.task, "late class | Audit every sibling site. | link\n", None, "")?;
    assert_eq!(written.len(), 1);
    desk.co("manager").lessons(&desk.task, "none\n", None, "")?;
    let rows = desk.rows();
    let rows: Vec<_> = rows.iter().map(said).collect();
    assert_eq!(
        rows,
        [
            (
                "developer",
                "dry-developer",
                "late class",
                "Audit every sibling site.",
                "link",
                true
            ),
            ("manager", "manager", "", "none", "", true),
        ]
    );
    let credential = format!("x | Use ghp_{} | y\n", "a".repeat(36));
    for (text, why) in [
        (credential.as_str(), "holds a credential"),
        ("only one field\n", "not `trigger | lesson | evidence`"),
        (" \n\n", "no lessons: one `trigger | lesson | evidence` per line"),
    ] {
        let refusal = desk.co("peer").lessons(&desk.task, text, None, "").refused();
        assert!(refusal.contains(why), "{text:?}: {refusal}");
    }
    assert!(!desk.file("lessons.md").contains("dry-peer"));
    Ok(())
}

/// test_the_manager_writes_a_subagents_lessons_under_its_position: with `--for`, the manager's rows take the
/// subagent's position and name, or the position alone; only the manager writes for a subagent, a name needs
/// `--for`, and a name, a position or a role outside the company's are refused. Break: drop the manager check, and
/// the peer's rows land as the architect's.
#[test]
fn the_manager_writes_a_subagents_lessons_under_its_position() -> Outcome {
    let desk = Desk::open()?;
    desk.co("manager").lessons(
        &desk.task,
        "late class | Audit every sibling site. | link\n",
        Some("team-lead"),
        "tl-58",
    )?;
    desk.co("manager")
        .lessons(&desk.task, "early | Ask first. | link\n", Some("architect"), "")?;
    let rows = desk.rows();
    let rows: Vec<_> = rows
        .iter()
        .map(|row| (row.role.as_str(), row.member.as_str()))
        .collect();
    assert_eq!(rows, [("team-lead", "tl-58"), ("architect", "architect")]);
    desk.write_as(
        "manager",
        Assigned {
            role: "reviewer".to_owned(),
            member: "local_reviewer".to_owned(),
            name: "rev-9".to_owned(),
            repo: None,
            reviews: String::new(),
        },
    )?;
    for (key, on_behalf, name, why) in [
        ("peer", Some("architect"), "", "only the manager"),
        ("manager", None, "tl-58", "with --for"),
        (
            "manager",
            Some("team-lead"),
            "TL 58",
            "the name 'TL 58' is not lowercase letters",
        ),
        (
            "manager",
            Some("team-lead"),
            "-tl",
            "the name '-tl' is not lowercase letters",
        ),
        (
            "manager",
            Some("team-lead"),
            "tl_58",
            "the name 'tl_58' is not lowercase letters",
        ),
        ("manager", Some("nobody"), "", "no position 'nobody'"),
        ("reviewer", None, "", "the reviewer holds no position"),
    ] {
        let refusal = desk.co(key).lessons(&desk.task, "none\n", on_behalf, name).refused();
        assert!(refusal.contains(why), "{key} {on_behalf:?} {name:?}: {refusal}");
    }
    assert_eq!(desk.rows().len(), 2);
    Ok(())
}

/// test_lessons_run_again_leave_each_row_once: a member that runs `co lessons` again, as after a write cut before its
/// commit, adds none of the rows the table holds, and a new line beside them still lands. Break: add every row, and
/// the second run writes `Audit.` twice.
#[test]
fn lessons_run_again_leave_each_row_once() -> Outcome {
    let desk = Desk::open()?;
    let rows = "late | Audit. | link\nsoon | Ask. | link\n";
    assert_eq!(desk.co("developer").lessons(&desk.task, rows, None, "")?.len(), 2);
    assert!(desk.co("developer").lessons(&desk.task, rows, None, "")?.is_empty());
    let more = format!("{rows}then | Read. | link\n");
    let added = desk.co("developer").lessons(&desk.task, &more, None, "")?;
    assert_eq!(
        added.iter().map(|lesson| lesson.lesson.as_str()).collect::<Vec<_>>(),
        ["Read."]
    );
    let text = desk.file("lessons.md");
    let counts = ["| Audit. |", "| Ask. |", "| Read. |"].map(|lesson| text.matches(lesson).count());
    assert_eq!(counts, [1, 1, 1]);
    Ok(())
}

/// A closed task takes each member's rows and its curator's marks as an open one does, and a credential stays
/// out of its lessons before the close and after it: the close refuses a planted `sk-` key, and `co lessons` refuses
/// one after the close, writing nothing. Break: scan an open task's rows alone, and the key lands after the close.
#[test]
fn a_closed_task_takes_lessons_and_marks_and_refuses_a_credential_as_an_open_one() -> Outcome {
    let desk = Desk::open()?;
    for step in [Step::Knowledge, Step::Learning] {
        desk.co("manager").step(&desk.task, step, "")?;
    }
    let key = format!("sk-{}", "a".repeat(40));
    let held = desk.file("lessons.md");
    let planted = format!("{held}| developer | dry-developer | x | Use {key} | y | 2026-11-01 | |\n");
    fs::write(desk.path("lessons.md"), planted)?;
    let refusal = desk.co("manager").step(&desk.task, Step::Done, "").refused();
    assert!(
        refusal.contains("holds a credential") && !refusal.contains(&key),
        "{refusal}"
    );
    fs::write(desk.path("lessons.md"), &held)?;
    assert_eq!(desk.co("manager").step(&desk.task, Step::Done, "")?.step(), Step::Done);
    let refusal = desk
        .co("developer")
        .lessons(&desk.task, &format!("x | Use {key} | y\n"), None, "")
        .refused();
    assert!(refusal.contains("holds a credential"), "{refusal}");
    assert_eq!(desk.file("lessons.md"), held);
    assert_eq!(
        desk.co("developer")
            .lessons(&desk.task, "late | Audit. | link\n", None, "")?
            .len(),
        1
    );
    desk.co("team-lead").curate(&desk.task, "1 accepted developer")?;
    let rows = desk.rows();
    let marks: Vec<(&str, &str)> = rows
        .iter()
        .map(|row| (row.member.as_str(), row.curator.as_str()))
        .collect();
    assert_eq!(marks, [("dry-developer", "accepted: developer.md")]);
    assert_eq!(desk.store().load(&desk.task)?.step(), Step::Done);
    Ok(())
}

/// Breaks: take any note's id, and a member closes its row with a note that is not there; compare no writer, and with
/// another member's.
#[test]
fn a_members_own_note_stands_for_its_lesson() -> Outcome {
    let desk = Desk::open()?;
    let id = desk.note(None, false)?;
    let missing = desk.co("developer").lessons(&desk.task, "N-0099", None, "").refused();
    assert!(missing.contains("no note N-0099"), "{missing}");
    let taken = desk.co("peer").lessons(&desk.task, &id.to_string(), None, "").refused();
    assert!(taken.contains("dry-developer's note"), "{taken}");
    let written = desk.co("developer").lessons(&desk.task, &id.to_string(), None, "")?;
    assert_eq!(written.iter().map(Lesson::note).collect::<Vec<_>>(), [Some(id)]);
    Ok(())
}
