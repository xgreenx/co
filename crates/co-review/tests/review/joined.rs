//! The small rows that ride with the one a member takes.

use std::fs;

use co_review::company::Took;

use crate::fixture::{Desk, Outcome};

/// The head of a plan's table.
const HEAD: &str = "| row | owner | files | after | points | state |\n|---|---|---|---|---|---|\n";

/// A desk with a developer where one take gives at most five points, and a plan of `rows`.
fn desk(rows: &[[&str; 5]]) -> Outcome<Desk> {
    let desk = Desk::open()?.allowing(5);
    desk.hire("dev-a", "developer", "claude")?;
    let mut plan = HEAD.to_owned();
    for [id, owner, files, after, points] in rows {
        plan += &format!("| {id}. bake | {owner} | {files} | {after} | {points} | open |\n");
    }
    fs::write(desk.store().root().join(&desk.task).join("plan.md"), plan)?;
    Ok(desk)
}

impl Desk {
    /// The rows that a take of `row` gives beside it, each written as taken.
    fn joining(&self, row: &str) -> Outcome<Vec<String>> {
        let Took { task, joined, .. } = self.co("dev-a").take(self.id(), row)?;
        let taken = |row: &co_store::Row| row.taker() == Some("dev-a") && task.row_takes.contains_key(row.id());
        assert!(joined.iter().all(taken), "{joined:?}");
        Ok(joined.iter().map(|row| row.id().to_owned()).collect())
    }
}

/// Breaks: leave the sum out, and `C` rides along; go in the plan's order alone, and `B` comes before `D`.
#[test]
fn small_rows_join_up_to_the_most_those_that_share_a_file_first() -> Outcome {
    let desk = desk(&[
        ["A", "free (developer)", "a.rs", "", "2"],
        ["B", "free (developer)", "b.rs", "", "1"],
        ["C", "free (developer)", "c.rs", "", "3"],
        ["D", "free (developer)", "a.rs", "", "1"],
        ["E", "free (developer)", "e.rs", "", "0"],
    ])?;
    assert_eq!(desk.joining("A")?, ["D", "B", "E"]);
    Ok(())
}

/// Breaks, each of which adds its row: read a wish, another role, a wait or missing points as free and small, or take a
/// workflow for a usual file.
#[test]
fn a_row_that_is_not_free_or_small_or_needs_another_reviewer_stays() -> Outcome {
    let desk = desk(&[
        ["A", "free (developer)", "a.rs", "", "1"],
        ["B", "dev-b", "a.rs", "", "1"],
        ["C", "free (architect)", "a.rs", "", "1"],
        ["D", "free (developer)", "a.rs", "A", "1"],
        ["E", "free (developer)", "a.rs", "", ""],
        ["F", "free (developer)", ".github/workflows/ci.yml", "", "1"],
        ["G", "free (developer)", ".github/**", "", "1"],
        ["H", "free (developer)", "crates/h/**", "", "1"],
    ])?;
    assert_eq!(desk.joining("A")?, ["H"]);
    Ok(())
}

/// Break: let rows join one above the most or one without points, and a big row brings more.
#[test]
fn a_big_row_and_one_without_points_go_alone() -> Outcome {
    for points in ["8", ""] {
        let desk = desk(&[
            ["A", "free (developer)", "a.rs", "", points],
            ["B", "free (developer)", "a.rs", "", "0"],
        ])?;
        assert!(desk.joining("A")?.is_empty(), "{points}");
    }
    Ok(())
}
