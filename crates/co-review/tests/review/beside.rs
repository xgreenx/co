//! The small rows that fit in one pull request with a row on offer.

use std::fs;

use co_fixtures::tasks::REPO;
use co_review::free::FreeRow;
use co_store::{
    Plan,
    roster::Roster,
};

use crate::fixture::{
    Desk,
    Outcome,
};

/// The head of a plan's table.
const HEAD: &str =
    "| row | owner | files | after | points | state |\n|---|---|---|---|---|---|\n";

/// The ids of the rows beside the first of `rows`: each its id, owner, files, what it waits for and its points.
fn beside(rows: &[[&str; 5]]) -> Outcome<Vec<String>> {
    let desk = Desk::open()?;
    desk.hire("dev-a", "developer", "claude")?;
    let mut plan = HEAD.to_owned();
    for [id, owner, files, after, points] in rows {
        plan += &format!(
            "| {id}. bake | {owner} | {REPO}: {files} | {after} | {points} | open |\n"
        );
    }
    fs::write(desk.store().root().join(&desk.task).join("plan.md"), &plan)?;
    let roster = Roster::of(desk.store())?;
    let co = desk.co("dev-a");
    let first = FreeRow {
        task: desk.task.clone(),
        row: Plan::from(plan.as_str()).open_rows().remove(0),
        reopened: None,
    };
    let rows = co
        .members_now(&roster)?
        .small
        .with(co.standing(&roster)?, &first, &[])?;
    Ok(rows.iter().map(|row| row.id().to_owned()).collect())
}

/// Breaks: leave the sum out, and `C` comes along; go in the plan's order alone, and `B` comes before `D`; or count the
/// repository's name as a file, and every row shares one.
#[test]
fn small_rows_fit_up_to_five_points_those_that_share_a_file_first() -> Outcome {
    let rows = beside(&[
        ["A", "free (developer)", "a.rs", "", "2"],
        ["B", "free (developer)", "b.rs", "", "1"],
        ["C", "free (developer)", "c.rs", "", "3"],
        ["D", "free (developer)", "a.rs", "", "1"],
        ["E", "free (developer)", "e.rs", "", "0"],
    ])?;
    assert_eq!(rows, ["D", "B", "E"]);
    Ok(())
}

/// Breaks, each of which adds its row: read a wish, another role, a wait or missing points as free and small, or take a
/// workflow, or the folder of them, for a usual file.
#[test]
fn a_row_that_is_not_free_or_small_or_needs_another_reviewer_stays_out() -> Outcome {
    let rows = beside(&[
        ["A", "free (developer)", "a.rs", "", "1"],
        ["B", "dev-b", "a.rs", "", "1"],
        ["C", "free (architect)", "a.rs", "", "1"],
        ["D", "free (developer)", "a.rs", "A", "1"],
        ["E", "free (developer)", "a.rs", "", ""],
        ["F", "free (developer)", ".github/workflows/ci.yml", "", "1"],
        ["G", "free (developer)", ".github/workflows/**", "", "1"],
        ["H", "free (developer)", "h.rs", "", "1"],
    ])?;
    assert_eq!(rows, ["H"]);
    Ok(())
}

/// A folder is no gate for the few files in it that ask for a further reviewer: the change itself is held against them.
/// Break: count a folder as each file under it.
#[test]
fn a_folder_that_holds_a_file_of_a_further_reviewer_stays_in() -> Outcome {
    let rows = beside(&[
        ["A", "free (developer)", "`docs/**`", "", "1"],
        ["B", "free (developer)", "`.github/**`", "", "2"],
    ])?;
    assert_eq!(rows, ["B"]);
    Ok(())
}

/// Break: ask for as many reviewers as usual, not for no further one.
#[test]
fn a_row_of_texts_alone_goes_beside_one_of_code() -> Outcome {
    let rows = beside(&[
        ["A", "free (developer)", "a.rs", "", "1"],
        ["B", "free (developer)", "texts/menu.md", "", "1"],
    ])?;
    assert_eq!(rows, ["B"]);
    Ok(())
}

/// Break: bound the number of rows beside their points.
#[test]
fn rows_of_no_points_all_go_together() -> Outcome {
    let rows = ["A", "B", "C", "D", "E", "F", "G"]
        .map(|id| [id, "free (developer)", "a.rs", "", "0"]);
    assert_eq!(beside(&rows)?, ["B", "C", "D", "E", "F", "G"]);
    Ok(())
}

/// Break: count missing points as none, or a big row as five.
#[test]
fn a_big_row_and_one_without_points_stand_alone() -> Outcome {
    for points in ["8", ""] {
        let small = ["B", "free (developer)", "a.rs", "", "0"];
        let rows = beside(&[["A", "free (developer)", "a.rs", "", points], small])?;
        assert!(rows.is_empty(), "{points}");
    }
    Ok(())
}
