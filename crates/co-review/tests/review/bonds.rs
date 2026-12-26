//! The rows of two repositories that do one thing together: what a plan may say of them, and both ends of each.

use co_core::TaskId;
use co_fixtures::tasks::REPO;
use co_review::plan::HandFile;
use co_store::task::Tasks as _;

use crate::fixture::{
    Desk,
    Outcome,
    Refused as _,
    SECOND_REPO,
};

/// A row of a plan: its id, the repository it works in, what it shares and its state.
type Line<'a> = (&'a str, &'a str, &'a str, &'a str);

/// A plan of `rows`.
fn plan(rows: &[Line<'_>]) -> String {
    let mut plan =
        "| task | owner | files | shares | state |\n|---|---|---|---|---|\n".to_owned();
    for (id, repo, shares, state) in rows {
        plan += &format!(
            "| {id}: it bakes | free (developer) | {repo} | {shares} | {state} |\n"
        );
    }
    plan
}

/// Its bonds, read by the developer: each row of `task` with the other end of each.
fn bonds(desk: &Desk, task: &TaskId, row: &str) -> Outcome<Vec<String>> {
    let bonds = desk.co("developer").bonds_of(task)?;
    Ok(bonds.of(row).iter().map(ToString::to_string).collect())
}

/// Breaks: read the end that names the other alone; or show a row that was dropped.
#[test]
fn a_bond_stands_at_both_ends_though_one_row_names_it() -> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    let rows = |state| {
        plan(&[
            ("Stream", REPO, "–", state),
            ("Marks", SECOND_REPO, "Stream: the marks", "open"),
        ])
    };
    let text = rows("open");
    let planned =
        desk.co("team-lead")
            .plan(&desk.rewrite(HandFile::Plan, &text, None))?;

    let id = desk.id();
    assert_eq!(
        bonds(&desk, id, "Marks")?,
        [format!("shares the marks with {id}/Stream")]
    );
    assert_eq!(
        bonds(&desk, id, "Stream")?,
        [format!("shares the marks with {id}/Marks")]
    );
    assert_eq!(
        desk.co("team-lead")
            .bonds_told(&desk.store().tasks()?.tasks, id, &planned)?,
        [
            format!("{id}/Stream shares the marks with {id}/Marks"),
            format!("{id}/Marks shares the marks with {id}/Stream"),
        ]
    );

    let text = rows("dropped");
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, &text, None))?;
    assert_eq!(bonds(&desk, id, "Marks")?, [] as [&str; 0]);
    Ok(())
}

/// Break: read the plan of the asked task alone.
#[test]
fn a_bond_of_another_task_stands_at_its_other_end_too() -> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    let page: TaskId = desk.open_task("The page")?.parse()?;
    let stream = plan(&[("Stream", REPO, "–", "open")]);
    let mut other = desk.rewrite(HandFile::Plan, &stream, None);
    other.task_id = &page;
    desk.co("manager").plan(&other)?;
    let marks = plan(&[(
        "Marks",
        SECOND_REPO,
        &format!("{page}/Stream: the marks"),
        "open",
    )]);
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, &marks, None))?;

    assert_eq!(
        bonds(&desk, &page, "Stream")?,
        [format!("shares the marks with {}/Marks", desk.id())]
    );
    Ok(())
}

/// The task of `Marks` stays with its members. Break: read its plan for the readers of the other task.
#[test]
fn a_bond_of_a_task_that_stays_with_its_members_is_told_there_alone() -> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    let page: TaskId = desk.open_task("The page")?.parse()?;
    let kept = format!("task = \"\"\nclosed = [\"{}\"]\n", desk.id());
    let at = tempfile::tempdir()?;
    let desk = desk.with_settings(at.path(), "notes.toml", &kept)?;
    let stream = plan(&[("Stream", REPO, "–", "open")]);
    let mut other = desk.rewrite(HandFile::Plan, &stream, None);
    other.task_id = &page;
    desk.co("manager").plan(&other)?;
    let shares = format!("{page}/Stream: the marks");
    let marks = plan(&[("Marks", SECOND_REPO, &shares, "open")]);
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, &marks, None))?;

    assert_eq!(bonds(&desk, &page, "Stream")?, [] as [&str; 0]);
    assert_eq!(bonds(&desk, desk.id(), "Marks")?.len(), 1);
    Ok(())
}

/// Breaks, each in turn: take a row that no plan has, of this plan or of another; an empty part; or two rows of one
/// repository.
#[test]
fn a_bond_that_cannot_be_is_refused_and_nothing_is_written() -> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    let held = desk.held("plan.md")?;
    for (repo, shares, why) in [
        (SECOND_REPO, "Steam: the marks", "which no plan has"),
        (SECOND_REPO, "T-0999/Stream: the marks", "which no plan has"),
        (SECOND_REPO, "Stream:", "is no `<row>: <what both share>`"),
        (
            REPO,
            "Stream: the marks",
            "`shares` is for rows of two repositories",
        ),
    ] {
        let text = plan(&[
            ("Stream", REPO, "–", "open"),
            ("Marks", repo, shares, "open"),
        ]);
        let refusal = desk
            .co("team-lead")
            .plan(&desk.rewrite(HandFile::Plan, &text, None))
            .refused();
        assert!(refusal.contains(why), "{shares}: {refusal}");
        assert!(refusal.contains("- Marks"), "{refusal}");
    }
    assert_eq!(desk.held("plan.md")?, held);
    Ok(())
}

/// Break: ask the cells of changed rows alone.
#[test]
fn a_write_that_takes_the_other_row_away_is_refused() -> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    let marks = ("Marks", SECOND_REPO, "Stream: the marks", "open");
    let both = plan(&[("Stream", REPO, "–", "open"), marks]);
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, &both, None))?;

    let alone = plan(&[marks]);
    let refusal = desk
        .co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, &alone, None))
        .refused();
    assert!(refusal.contains("which no plan has"), "{refusal}");
    Ok(())
}
