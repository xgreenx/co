//! A task's `lessons.md` table: the rows `co lessons` writes, the marks `co curate` sets, and the members who still owe
//! a row (test_flow.py's and test_task.py's cases on the table).

use std::error::Error;

use co_core::{Assigned, At, Body, Created, Event};
use co_ledger::lessons::{Lesson, LessonError, Mark, Marks, Owing, Table};
use co_store::task::Task;
use jiff::civil::{Date, date};

type Outcome = Result<(), Box<dyn Error>>;

/// The table `co lessons` writes under, as the task template holds it.
const TEMPLATE: &str = "# T-0001 Title: lessons\n\nWritten at step 12.\n\n\
                        | role | member | trigger | lesson | evidence | date | curator |\n|---|---|---|---|---|---|---|\n";

/// The files of `knowledge/roles/` an accepted lesson goes into, and `all`.
const TARGETS: [&str; 4] = ["all", "architect", "developer", "manager"];

/// The day `co lessons` writes these rows on.
const TODAY: Date = date(2026, 11, 1);

/// The row `co lessons` writes for a developer's line.
fn developer(line: &str) -> Result<String, LessonError> {
    Lesson::of_line("developer", "dry-developer", line, TODAY).map(|lesson| format!("{lesson}\n"))
}

fn curators(text: &str) -> Vec<String> {
    Table::from(text)
        .lessons()
        .iter()
        .map(|row| row.curator.clone())
        .collect()
}

/// `text` with the marks `marks` sets.
fn curated(text: &str, marks: &str) -> Result<String, Box<dyn Error>> {
    let marks = Marks::parse(marks, TARGETS)?;
    Ok(Table::from(text).marked(text, &marks)?)
}

/// test_marks_are_set_on_their_rows_alone
#[test]
fn marks_are_set_on_their_rows_alone() -> Outcome {
    let text = format!(
        "{TEMPLATE}{}| architect | dry-architect | early | Read a \\| b. | link | 2026-11-01 | |\n{}",
        developer("late | Audit. | link")?,
        developer("often | Ask. | link")?
    );
    let marked = curated(
        &text,
        "3 rejected stands in CORE | LN-55\n\n1 accepted all, \"Audit\"\n",
    )?;
    assert_eq!(
        curators(&marked),
        ["accepted: all.md, \"Audit\"", "", "rejected: stands in CORE | LN-55"]
    );
    assert_eq!(
        marked
            .replace(" accepted: all.md, \"Audit\" |", " |")
            .replace(" rejected: stands in CORE \\| LN-55 |", " |"),
        text
    );
    let rows = Table::from(marked.as_str());
    assert_eq!(rows.lessons()[1].lesson, "Read a | b.");
    let again = curated(&marked, "2 accepted: architect.md; seen twice")?;
    assert_eq!(curators(&again)[1], "accepted: architect.md; seen twice");
    Ok(())
}

/// test_one_refused_line_sets_no_mark
///
/// The marks themselves: a refused line sets none. A credential and a text with no mark are `co curate`'s
/// refusals, before the table is read.
#[test]
fn one_refused_line_sets_no_mark() -> Outcome {
    let text = format!(
        "{TEMPLATE}{}{}",
        developer("late | Audit. | link")?,
        developer("early | Read. | link")?
    );
    let text = curated(&text, "1 rejected once")?;
    for (marks, why) in [
        ("2 rejected no\n3 rejected no", "no row 3: the table has 2"),
        ("0 rejected no", "no row 0"),
        ("2 rejected no\n1 rejected again", "row 1 holds a mark: rejected: once"),
        ("2 rejected no\n2 accepted all", "row 2 is marked twice"),
        ("2 accepted docs, there", "\"docs,\" is no target"),
        ("2 accepted all/../../x", "is no target"),
        ("2 accepted allx", "is no target"),
        ("2 rejected", "not `<n> accepted|rejected"),
        ("2 kept all", "not `<n> accepted|rejected"),
        ("row 2 rejected no", "not `<n> accepted|rejected"),
        ("x rejected no", "not `<n> accepted|rejected"),
    ] {
        let refused = curated(&text, marks).map(|_| ()).map_err(|e| e.to_string());
        assert!(
            refused.as_ref().is_err_and(|e| e.contains(why)),
            "{marks:?}: {refused:?}"
        );
    }
    assert!(Marks::parse(" \n", TARGETS)?.is_empty());
    assert_eq!(curators(&text), ["rejected: once", ""]);
    Ok(())
}

/// test_rows_under_a_header_older_than_the_member_column_or_cut_short_are_marked_too
#[test]
fn rows_under_a_header_older_than_the_member_column_or_cut_short_are_marked_too() -> Outcome {
    let text = "# lessons\n\n| role | trigger | lesson | evidence | date | curator |\n|---|---|---|---|---|---|\n\
                | developer | dev | late | Audit. | link | 2026-11-01 | |\n| developer | early | Read. | link |\n\
                | architect | often | Ask. | link | 2026-11-01 | |\n\nAfter the table.\n";
    let marked = curated(text, "1 rejected a\n2 rejected b\n3 accepted architect")?;
    assert_eq!(
        marked.lines().skip(4).collect::<Vec<_>>(),
        [
            "| developer | dev | late | Audit. | link | 2026-11-01 | rejected: a |",
            "| developer | early | Read. | link | | rejected: b |",
            "| architect | often | Ask. | link | 2026-11-01 | accepted: architect.md |",
            "",
            "After the table."
        ]
    );
    let refused = curated("| role | lesson |\n|---|---|\n| developer | Audit. |\n", "1 rejected a");
    assert_eq!(
        refused.map_err(|e| e.to_string()),
        Err("row 1's table has no curator column".to_owned())
    );
    Ok(())
}

/// test_a_mark_keeps_every_other_character_whatever_ends_its_row
#[test]
fn a_mark_keeps_every_other_character_whatever_ends_its_row() -> Outcome {
    let header = TEMPLATE.split_once("\n\n| role").map_or(TEMPLATE, |(_, table)| table);
    let table: String = format!("| role{header}")
        + &[
            ("a", "\n"),
            ("b", "\r\n"),
            ("c", "\u{2028}"),
            ("d", "\u{b}"),
            ("e", "\u{c}"),
            ("f", "\u{85}"),
            ("g", "\u{1e}"),
            ("h", ""),
        ]
        .map(|(lesson, end)| format!(" | developer | dev | late | {lesson}. | link | 2026-11-01 | |\t{end}"))
        .concat();
    for n in 1..=8 {
        let marked = curated(&table, &format!("{n} rejected no"))?;
        assert_eq!(marked.replace("| rejected: no |", "| |"), table, "row {n}");
        let expected: Vec<&str> = (1..=8).map(|at| if at == n { "rejected: no" } else { "" }).collect();
        assert_eq!(curators(&marked), expected, "row {n}");
    }
    Ok(())
}

/// test_a_lessons_table_without_the_member_column_matches_by_position: its rows name no member, so members match by
/// position alone.
#[test]
fn a_lessons_table_without_the_member_column_matches_by_position() -> Outcome {
    let table = Table::from(
        "| role | trigger | lesson | evidence | date | curator |\n|---|---|---|---|---|---|\n\
         | developer | x | Write the test first. | link | 2026-11-01 | accepted |\n",
    );
    assert_eq!(
        table
            .lessons()
            .iter()
            .map(|r| (
                r.role.as_str(),
                r.member.as_str(),
                r.lesson.as_str(),
                r.curator.as_str()
            ))
            .collect::<Vec<_>>(),
        [("developer", "", "Write the test first.", "accepted")]
    );
    let owed: Vec<String> = table.owing(&task()?, &[]).iter().map(Owing::to_string).collect();
    assert_eq!(owed, ["manager"], "both developers count as written");
    Ok(())
}

/// test_task.py's task: its manager, and two developers.
fn task() -> Result<Task, Box<dyn Error>> {
    with_developers(&[("local_dev", "dry-developer"), ("local_peer", "dry-peer")])
}

/// A task with its manager and `developers`, each a session and its name.
fn with_developers(developers: &[(&str, &str)]) -> Result<Task, Box<dyn Error>> {
    let at: At = "2026-11-01T10:00:00+00:00".parse()?;
    let event = |session: &str, body: Body| Event {
        at,
        session: session.into(),
        body,
    };
    let developer = |session: &str, name: &str| Assigned {
        role: "developer".into(),
        member: session.into(),
        name: name.into(),
        repo: None,
        reviews: String::new(),
    };
    let created = Created {
        title: "Lessons".into(),
        repos: vec!["ada/company".into()],
    };
    let events = [event("local_manager", created.into())]
        .into_iter()
        .chain(
            developers
                .iter()
                .map(|(session, name)| event("local_manager", developer(session, name).into())),
        )
        .collect();
    Ok(Task::fold("T-0001", events)?)
}

#[test]
fn an_empty_member_cell_counts_for_nobody_but_the_manager() -> Outcome {
    let text = format!("{TEMPLATE}| developer | | x | none | | 2026-11-01 | |\n");
    let table = Table::from(text.as_str());
    let owed: Vec<String> = table.owing(&task()?, &[]).iter().map(Owing::to_string).collect();
    assert_eq!(owed, ["manager", "developer dry-developer", "developer dry-peer"]);
    let text = format!("{text}| manager | | | none | | 2026-11-01 | |\n");
    let table = Table::from(text.as_str());
    let owed: Vec<String> = table.owing(&task()?, &[]).iter().map(Owing::to_string).collect();
    assert_eq!(owed, ["developer dry-developer", "developer dry-peer"]);
    Ok(())
}

/// A member the task never named is matched by a row with an empty member cell, as Python's `wrote` compares the
/// names; a named one is not. Red when an empty cell counts for nobody: the unnamed developer would owe a row it
/// cannot write, since its rows are written with no name.
#[test]
fn an_empty_member_cell_stands_for_an_unnamed_member() -> Outcome {
    let task = with_developers(&[("local_dev", "dry-developer"), ("local_anon", "")])?;
    let text = format!("{TEMPLATE}| developer | | x | none | | 2026-11-01 | |\n");
    let table = Table::from(text.as_str());
    let owed: Vec<String> = table.owing(&task, &[]).iter().map(Owing::to_string).collect();
    assert_eq!(owed, ["manager", "developer dry-developer"]);
    Ok(())
}

/// The members owing a row, by session for the messages that ask them: the manager by its position whatever its
/// row's member cell says, a developer by name, and the `exempt` sessions left out.
#[test]
fn a_member_owes_a_row_until_one_stands_for_it() -> Outcome {
    let task = task()?;
    let text = format!(
        "{TEMPLATE}| manager | someone | | none | | 2026-11-01 | |\n{}",
        developer("none")?
    );
    let table = Table::from(text.as_str());
    assert_eq!(
        table.owing(&task, &[]),
        [Owing {
            session: "local_peer",
            role: "developer",
            name: "dry-peer",
        }]
    );
    assert_eq!(table.owing(&task, &["local_peer"]), []);
    Ok(())
}

/// test_co_lessons_writes_each_members_rows_attributed_and_scanned
///
/// The rows' part: each line is attributed and dated, `none` stands alone, and a line of another shape is refused.
#[test]
fn co_lessons_writes_each_members_rows_attributed() -> Outcome {
    let of_line = |line| Lesson::of_line("developer", "dry-developer", line, TODAY);
    let lesson = of_line("late class | Audit every sibling site. | link")?;
    assert_eq!(
        lesson.to_string(),
        "| developer | dry-developer | late class | Audit every sibling site. | link | 2026-11-01 | |"
    );
    assert!(!lesson.none());
    let none = of_line(" None ")?;
    assert_eq!(
        none.to_string(),
        "| developer | dry-developer | | none | | 2026-11-01 | |"
    );
    assert!(none.none());
    let note = of_line(" N-0012 ")?;
    assert_eq!((note.note(), note.none()), (Some("N-0012".parse()?), true));
    for line in ["N-12", "only one field", "a |  | c", "a | b", "a | b | c | d"] {
        assert_eq!(of_line(line), Err(LessonError::Unshaped(line.to_owned())));
    }
    Ok(())
}

/// The table reads each lesson's row back as that lesson, a `|` or a backslash in a cell and an empty cell included.
/// Break: write a cell's `|` bare, and the row reads as one of eight cells.
#[test]
fn the_table_reads_a_lessons_row_back() -> Outcome {
    let written = Lesson::of_line("developer", "dry-developer", "late | Audit. | link", TODAY)?;
    let curated = Lesson {
        trigger: String::new(),
        lesson: "Read a | b \\| c.".to_owned(),
        curator: "rejected: x | y".to_owned(),
        ..written.clone()
    };
    let text = format!("{TEMPLATE}{written}\n{curated}\n");
    assert_eq!(Table::from(text.as_str()).lessons(), [written, curated]);
    Ok(())
}

/// A lesson its member wrote before is a repeat on any day and whatever its mark; another member's, or another
/// evidence, is not. Break: compare whole lessons, and `co lessons` run again on the next day writes each row twice.
#[test]
fn a_lesson_repeats_whatever_its_day_and_mark() -> Outcome {
    let lesson = Lesson::of_line("developer", "dry-developer", "late | Audit. | link", TODAY)?;
    let marked = Lesson {
        date: "2026-10-30".to_owned(),
        curator: "accepted: all.md".to_owned(),
        ..lesson.clone()
    };
    assert!(lesson.repeats(&marked));
    let peers = Lesson {
        member: "dry-peer".to_owned(),
        ..lesson.clone()
    };
    let shown_elsewhere = Lesson {
        evidence: "another link".to_owned(),
        ..lesson.clone()
    };
    assert!(!lesson.repeats(&peers) && !lesson.repeats(&shown_elsewhere));
    Ok(())
}

/// A mark's text keeps its pipes escaped in the curator cell.
#[test]
fn a_mark_escapes_its_pipes() {
    assert_eq!(
        Mark::Rejected("a | b \\| c".to_owned()).to_string(),
        "rejected: a \\| b \\| c"
    );
    assert_eq!(Mark::Accepted("all.md".to_owned()).to_string(), "accepted: all.md");
}
