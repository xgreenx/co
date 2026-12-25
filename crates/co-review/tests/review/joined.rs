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
