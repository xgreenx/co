//! test_flow.py's HandFiles cases of `co curate`: a task's own manager or team lead marks the rows of its
//! `lessons.md`, each mark in its row's curator cell, and one refused line sets none; and who marks them, once every
//! member wrote its row.

use std::fs;

use co_ledger::lessons::Table;
use co_review::lessons::ToCurate;

use crate::fixture::{Desk, Outcome, Refused};

/// The staffed task's members that owe a row, by position and name: its manager and the five of co-fixtures.
const OWING: [(&str, &str); 6] = [
    ("manager", "manager"),
    ("developer", "dry-developer"),
    ("developer", "dry-peer"),
    ("team-lead", "dry-team-lead"),
    ("security-auditor", "dry-security-auditor"),
    ("architect", "dry-architect"),
];

impl Desk {
    /// `rows` appended to the task's `lessons.md` as written.
    fn add_rows(&self, rows: &[String]) -> Outcome {
        let held = self.file("lessons.md");
        let added: String = rows.iter().map(|row| format!("{row}\n")).collect();
        fs::write(self.path("lessons.md"), format!("{held}{added}"))?;
        Ok(())
    }

    /// The developer's lessons, one `trigger | lesson | evidence` each, as `co lessons` writes their rows.
    fn developer_wrote(&self, lines: &[&str]) -> Outcome {
        let rows: Vec<String> = lines
            .iter()
            .map(|line| format!("| developer | dry-developer | {line} | 2026-11-01 | |"))
            .collect();
        self.add_rows(&rows)
    }

    /// Each row's curator cell, in order.
    fn curators(&self) -> Vec<String> {
        Table::from(self.file("lessons.md").as_str())
            .lessons()
            .iter()
            .map(|row| row.curator.clone())
            .collect()
    }
}

/// test_the_tasks_own_manager_or_team_lead_writes, its `co curate` half: neither another member of the task nor a
/// team lead of the staff that is no member of it marks a row, and the file is kept. Break: drop the position check
/// in `Company::curate`, and the developer's mark is set.
#[test]
fn only_the_tasks_own_manager_or_team_lead_marks() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("lead-9", "team-lead", "claude")?;
    desk.developer_wrote(&["late | Audit. | link"])?;
    let before = desk.file("lessons.md");
    for key in ["developer", "architect", "security-auditor", "lead-9"] {
        let refusal = desk.co(key).curate(&desk.task, "1 rejected no").refused();
        assert!(!refusal.is_empty(), "{key} marked a row");
    }
    assert_eq!(desk.file("lessons.md"), before);
    Ok(())
}

/// `co curate` writes the marks into the task's file and answers with each row it marked. `co-ledger` tests how a mark
/// is read and set. Break: answer each row as it read before the marks, and the answer ends in an empty mark.
#[test]
fn a_mark_is_written_and_answered_with_its_row() -> Outcome {
    let desk = Desk::open()?;
    desk.developer_wrote(&["late | Audit. | link", "early | Read. | link"])?;
    let marked = desk.co("team-lead").curate(&desk.task, "1 accepted all, \"Audit\"")?;
    assert_eq!(desk.curators(), ["accepted: all.md, \"Audit\"", ""]);
    let said: Vec<String> = marked.iter().map(ToString::to_string).collect();
    assert_eq!(
        said,
        ["row 1, developer dry-developer, Audit.: accepted: all.md, \"Audit\""]
    );
    Ok(())
}

/// A text with a line the table refuses, a credential or no mark sets none of its marks; `manager` is a target beside
/// the staff's roles. Break: drop the credential check, and row 2 takes the token.
#[test]
fn one_refused_line_sets_no_mark() -> Outcome {
    let desk = Desk::open()?;
    desk.developer_wrote(&["late | Audit. | link", "early | Read. | link"])?;
    let credential = format!("2 rejected ghp_{}", "a".repeat(36));
    for (text, why) in [
        ("2 rejected no\n3 rejected no", "no row 3: the table has 2"),
        (credential.as_str(), "credential"),
        (" \n", "no marks"),
    ] {
        let refusal = desk.co("manager").curate(&desk.task, text).refused();
        assert!(refusal.contains(why), "{text:?}: {refusal}");
    }
    assert_eq!(desk.curators(), ["", ""]);
    desk.co("manager").curate(&desk.task, "2 accepted manager")?;
    assert_eq!(desk.curators(), ["", "accepted: manager.md"]);
    Ok(())
}

/// test_a_file_that_is_no_utf8_is_refused_and_kept, its `lessons.md` half. Break: read the file lossily, and the
/// mark is set over a replaced byte.
#[test]
fn a_lessons_file_that_is_no_utf8_is_refused_and_kept() -> Outcome {
    let desk = Desk::open()?;
    desk.developer_wrote(&["late | Audit. | link"])?;
    let mut held = fs::read(desk.path("lessons.md"))?;
    held.extend_from_slice(b"caf\xe9\n");
    fs::write(desk.path("lessons.md"), &held)?;
    let refusal = desk.co("manager").curate(&desk.task, "1 rejected no").refused();
    assert!(refusal.contains("lessons.md is not UTF-8"), "{refusal}");
    assert_eq!(fs::read(desk.path("lessons.md"))?, held);
    Ok(())
}

/// `co lessons`' word to the curator: none while a member owes a row; once every member wrote one, the task's team
/// lead and the rows written that hold no mark, `none` rows left out; none again once each is marked. Break: count
/// the `none` rows, and the curator is told of five rows where one waits.
#[test]
fn the_curator_hears_of_the_rows_waiting_once_every_member_wrote() -> Outcome {
    let desk = Desk::open()?;
    let co = desk.co("manager");
    desk.developer_wrote(&["late | Audit. | link"])?;
    assert_eq!(co.to_curate(&desk.task)?, None);
    let nones: Vec<String> = OWING
        .iter()
        .filter(|(_, name)| *name != "dry-developer")
        .map(|(role, name)| format!("| {role} | {name} | | none | | 2026-11-01 | |"))
        .collect();
    desk.add_rows(&nones)?;
    let waiting = ToCurate {
        curator: "local_team-lead".to_owned(),
        waiting: 1,
    };
    assert_eq!(co.to_curate(&desk.task)?, Some(waiting));
    co.curate(&desk.task, "1 rejected no")?;
    assert_eq!(co.to_curate(&desk.task)?, None);
    Ok(())
}
