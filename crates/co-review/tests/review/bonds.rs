//! The rows of two repositories that do one thing together: what a plan may say of them, and both ends of each.

use std::fs;

use co_core::{
    TakeSaid,
    Taken,
    TaskId,
};
use co_fixtures::tasks::REPO;
use co_review::{
    company::CompanyError,
    plan::{
        HandFile,
        Planned,
    },
    plan_row::RowWrite,
    split::SplitAnswer,
    worded::WordAnswer,
};
use co_store::{
    NewCell,
    task::Tasks as _,
};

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

impl Desk {
    /// The bonds of `row` of `task`, as the developer reads them.
    fn bonds(&self, task: &TaskId, row: &str) -> Outcome<Vec<String>> {
        let bonds = self.co("developer").bonds_of(task)?;
        Ok(bonds.of(row).iter().map(ToString::to_string).collect())
    }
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
        desk.bonds(id, "Marks")?,
        [format!("shares the marks with {id}/Stream")]
    );
    assert_eq!(
        desk.bonds(id, "Stream")?,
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
    assert_eq!(desk.bonds(id, "Marks")?, [] as [&str; 0]);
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
        desk.bonds(&page, "Stream")?,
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

    assert_eq!(desk.bonds(&page, "Stream")?, [] as [&str; 0]);
    assert_eq!(desk.bonds(desk.id(), "Marks")?.len(), 1);
    Ok(())
}

/// The page's texts stay with its members, and a writer of another task learns nothing of its plan. Breaks: refuse a row
/// that it has not in other words than one that it has; or say of a cell that stood that its row is gone.
#[test]
fn what_the_plan_of_a_closed_task_holds_is_told_to_no_other_writer() -> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    let page: TaskId = desk.open_task("The page")?.parse()?;
    let of_page = |desk: &Desk, row: &str| -> Outcome {
        let text = plan(&[(row, REPO, "–", "open")]);
        let mut other = desk.rewrite(HandFile::Plan, &text, None);
        other.task_id = &page;
        desk.co("manager").plan(&other)?;
        Ok(())
    };
    let marks = |row: &str| {
        let shares = format!("{page}/{row}: the marks");
        plan(&[("Marks", SECOND_REPO, &shares, "open")])
    };
    of_page(&desk, "Stream")?;
    let stood = marks("Stream");
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, &stood, None))?;

    let at = tempfile::tempdir()?;
    let kept = format!("task = \"\"\nclosed = [\"{page}\"]\n");
    let desk = desk.with_settings(at.path(), "notes.toml", &kept)?;
    of_page(&desk, "Flow")?;
    assert_eq!(
        desk.bonds(desk.id(), "Marks")?,
        [format!("shares the marks with {page}/Stream")]
    );
    for row in ["Flow", "Guess"] {
        let refusal = desk
            .co("team-lead")
            .plan(&desk.rewrite(HandFile::Plan, &marks(row), None))
            .refused();
        let words = format!(
            "- Marks shares with {page}/{row}, which is of a task whose texts stay with its members"
        );
        assert!(refusal.contains(&words), "{refusal}");
    }
    Ok(())
}

/// Breaks, each in turn: take a row that no plan has, of this plan or of another; an empty part; two rows of one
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
        (SECOND_REPO, "Marks: the marks", "which is the row itself"),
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

/// Break: read where a row works from its files cell, and a row whose cell was edited after its take is of the repository
/// that nobody works in.
#[test]
fn a_taken_row_is_bound_where_its_take_says() -> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    let took = Taken {
        role: "developer".to_owned(),
        member: "local_developer".to_owned(),
        name: "dry-developer".to_owned(),
        row: "Stream".to_owned(),
        repos: vec![SECOND_REPO.to_owned()],
        word: None,
        leaves: None,
        said: TakeSaid::default(),
    };
    desk.write_as("developer", took)?;
    let stream = ("Stream", REPO, "–", "open");
    let marks = ("Marks", REPO, "Stream: the marks", "open");
    let owner = "dry-developer (took; was free (developer))";
    let taken = |rows: &[Line<'_>]| plan(rows).replacen("free (developer)", owner, 1);
    fs::write(desk.path("plan.md"), taken(&[stream]))?;
    let text = taken(&[stream, marks]);
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, &text, None))?;
    let stream = format!("shares the marks with {}/Stream", desk.id());
    assert_eq!(desk.bonds(desk.id(), "Marks")?, [stream]);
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

/// The other row has another id in its own plan, which asks nobody of this one. Break: show the bond as if the row were
/// there.
#[test]
fn a_bond_whose_other_row_is_gone_says_so() -> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    let page: TaskId = desk.open_task("The page")?.parse()?;
    let shares = format!("{page}/Stream: the marks");
    let marks = plan(&[("Marks", SECOND_REPO, &shares, "open")]);
    for (row, told) in [("Stream", ""), ("Flow", ", which no plan has now")] {
        let stream = plan(&[(row, REPO, "–", "open")]);
        let mut other = desk.rewrite(HandFile::Plan, &stream, None);
        other.task_id = &page;
        desk.co("manager").plan(&other)?;
        desk.co("team-lead")
            .plan(&desk.rewrite(HandFile::Plan, &marks, None))?;
        let bonds = desk.bonds(desk.id(), "Marks")?;
        let [bond] = bonds.as_slice() else {
            return Err(format!("{row}: {bonds:?}").into());
        };
        let begins = format!("shares the marks with {page}/Stream{told}");
        assert!(bond.starts_with(&begins), "{bond}");
        assert_eq!(bond.contains("no plan"), !told.is_empty(), "{bond}");
    }
    Ok(())
}

const SPEC: &str = "| name | feature | state |\n|---|---|---|\n| Talk | A task has a chat. | |\n| Files | Pictures open in it. | |\n";

/// A plan without a column `shares`, of rows by their id, repository and feature.
fn unshared(rows: &[(&str, &str, &str)]) -> String {
    let mut plan =
        "| task | owner | files | feature | state |\n|---|---|---|---|---|\n".to_owned();
    for (id, repo, feature) in rows {
        plan += &format!(
            "| {id}: it bakes | free (developer) | {repo} | {feature} | open |\n"
        );
    }
    plan
}

impl Desk {
    /// The lead writes the row `Marks` of `repo` for `feature` below the row `Stream`, with `shares` where some is given.
    fn adds_marks(
        &self,
        (repo, feature): (&str, &str),
        shares: Option<&str>,
    ) -> Result<Planned, CompanyError> {
        let cell = |heading: &str, text: &str| NewCell {
            heading: heading.to_owned(),
            text: text.to_owned(),
        };
        let mut cells = vec![
            cell("owner", "free (developer)"),
            cell("files", repo),
            cell("feature", feature),
        ];
        cells.extend(shares.map(|text| cell("shares", text)));
        let row = RowWrite {
            row: "Marks",
            below: Some("Stream"),
            cells: &cells,
            more: Some("it bakes"),
            steps: None,
        };
        self.co("team-lead").plan_row(
            self.id(),
            row,
            SplitAnswer::Missing,
            WordAnswer::Missing,
        )
    }
}

/// Breaks, each in turn: ask of no row; ask where both rows have a repository in common, or serve different features; take a
/// silent cell for `none`; write the column where the row is refused; or tell
/// each row of the table as changed by it.
#[test]
fn a_new_row_says_what_it_shares_with_a_row_of_its_feature_in_another_repository()
-> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    fs::write(desk.path("spec.md"), SPEC)?;
    let held = unshared(&[("Stream", REPO, "Talk")]);
    let marks = |shares| desk.adds_marks((SECOND_REPO, "Talk"), shares);
    let begins = || fs::write(desk.path("plan.md"), &held);

    begins()?;
    for silent in [None, Some("–")] {
        let refusal = marks(silent).refused();
        let id = desk.id();
        for part in [
            "- `Marks` says nothing in its cell `shares`".to_owned(),
            format!("  - {id}/Stream in {REPO}: {id}/Talk\n"),
        ] {
            assert!(refusal.contains(&part), "{part}: {refusal}");
        }
        assert_eq!(desk.file("plan.md"), held);
    }

    let planned = marks(Some("Stream: the marks"))?;
    assert_eq!(planned.added().len(), 1, "the new row alone");
    assert_eq!(
        desk.file("plan.md"),
        format!(
            "| task | owner | files | feature | state | shares |\n|---|---|---|---|---|---|\n\
             | Stream: it bakes | free (developer) | {REPO} | Talk | open |  |\n\
             | Marks: it bakes | free (developer) | {SECOND_REPO} | Talk | open | Stream: the marks |\n"
        )
    );
    assert_eq!(desk.bonds(desk.id(), "Stream")?.len(), 1);

    begins()?;
    marks(Some("none"))?;
    assert_eq!(desk.bonds(desk.id(), "Stream")?, [] as [&str; 0]);
    for apart in [(REPO, "Talk"), (SECOND_REPO, "Files")] {
        begins()?;
        desk.adds_marks(apart, None)?;
    }
    Ok(())
}

/// Breaks: ask of a row that stood; pass over a row of another open task; or name what a task whose texts stay with its
/// members has.
#[test]
fn a_row_of_another_task_is_the_other_side_too() -> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    let page: TaskId = desk.open_task("The page")?.parse()?;
    fs::write(desk.path("spec.md"), SPEC)?;
    let foreign = format!("{}/Talk", desk.id());
    let text = unshared(&[("Stream", REPO, &foreign)]);
    let mut other = desk.rewrite(HandFile::Plan, &text, None);
    other.task_id = &page;
    desk.co("manager").plan(&other)?;

    let text = unshared(&[("Marks", SECOND_REPO, "Talk")]);
    let writes = |desk: &Desk| {
        desk.co("team-lead")
            .plan(&desk.rewrite(HandFile::Plan, &text, None))
    };
    let refusal = writes(&desk).refused();
    let stream = format!("  - {page}/Stream in {REPO}: {foreign}\n");
    assert!(refusal.contains(&stream), "{refusal}");

    // The same row once it stands, and then a new one where the other task's texts stay with its members.
    fs::write(desk.path("plan.md"), &text)?;
    let more = text.replace("it bakes", "it bakes more");
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, &more, None))?;
    fs::write(desk.path("plan.md"), "")?;
    let at = tempfile::tempdir()?;
    let kept = format!("task = \"\"\nclosed = [\"{page}\"]\n");
    writes(&desk.with_settings(at.path(), "notes.toml", &kept)?)?;
    Ok(())
}

/// Breaks: ask of both rows of a pair; ask though the other new one names this one; or though it says `none`.
#[test]
fn two_new_rows_say_once_what_they_share() -> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    fs::write(desk.path("spec.md"), SPEC)?;
    let pair = |shares: &str| {
        format!(
            "| task | owner | files | feature | shares | state |\n|---|---|---|---|---|---|\n\
             | Stream: it bakes | free (developer) | {REPO} | Talk |  | open |\n\
             | Marks: it bakes | free (developer) | {SECOND_REPO} | Talk | {shares} | open |\n"
        )
    };
    let writes = |shares: &str| {
        let text = pair(shares);
        desk.co("team-lead")
            .plan(&desk.rewrite(HandFile::Plan, &text, None))
    };
    let refusal = writes("").refused();
    assert_eq!(refusal.matches("says nothing in its cell").count(), 1);
    assert!(refusal.contains("- `Stream` says nothing"), "{refusal}");
    writes("Stream: the marks")?;
    fs::write(desk.path("plan.md"), "")?;
    writes("none")?;
    Ok(())
}

/// Break: add the column to a plan that was edited by hand, and each of its rows counts as edited there.
#[test]
fn a_row_adds_no_column_to_a_plan_that_was_edited_by_hand() -> Outcome {
    let desk = Desk::committed()?;
    desk.co("manager")
        .plan(&desk.rewrite(HandFile::Spec, SPEC, None))?;
    let held = unshared(&[("Stream", REPO, "Talk")]);
    desk.co("manager")
        .plan(&desk.rewrite(HandFile::Plan, &held, None))?;
    let edited = held.replace("it bakes", "it bakes twice");
    fs::write(desk.path("plan.md"), &edited)?;
    let cells = [NewCell {
        heading: "shares".to_owned(),
        text: "–".to_owned(),
    }];
    let row = RowWrite {
        row: "Stream",
        below: None,
        cells: &cells,
        more: None,
        steps: None,
    };
    let refused = desk
        .co("manager")
        .plan_row(desk.id(), row, SplitAnswer::Missing, WordAnswer::Missing)
        .refused();
    assert!(refused.contains("adds the column `shares`"), "{refused}");
    assert_eq!(desk.file("plan.md"), edited);
    Ok(())
}

/// Break: ask what a row shares that was added by hand, without a word of that.
#[test]
fn a_question_on_what_a_row_shares_says_that_it_was_added_by_hand() -> Outcome {
    let desk = Desk::committed()?.with_second_repo()?;
    let writes = |file: HandFile, text: &str| {
        desk.co("manager").plan(&desk.rewrite(file, text, None))
    };
    writes(HandFile::Spec, SPEC)?;
    let stream = ("Stream", REPO, "Talk");
    writes(HandFile::Plan, &unshared(&[stream]))?;
    let edited = unshared(&[stream, ("Marks", SECOND_REPO, "Talk")]);
    fs::write(desk.path("plan.md"), &edited)?;
    let refused = writes(HandFile::Plan, &edited).refused();
    assert!(refused.contains("- `Marks` says nothing"), "{refused}");
    let past =
        "edited past `co plan`, and this write is judged for that too: rows Marks.";
    assert!(refused.contains(past), "{refused}");
    Ok(())
}
