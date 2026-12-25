//! The free rows a member can take now, over all open tasks.

use std::collections::BTreeSet;
use std::fs;

use co_core::{DecisionId, Moved, Orbit};
use co_store::roster::Roster;

use crate::fixture::{Desk, Outcome};

/// The head of a plan's table.
const HEAD: &str = "| row | owner | files | runs in parallel with | state |\n|---|---|---|---|---|\n";

impl Desk {
    /// Writes the plan of `task`: each of `rows` its label, role, the rows beside it and state.
    fn frees(&self, task: &str, rows: &[(&str, &str, &str, &str)]) -> Outcome {
        let mut text = HEAD.to_owned();
        for (label, role, beside, state) in rows {
            text += &format!("| {label} | free ({role}) | docs/flow.md | {beside} | {state} |\n");
        }
        Ok(fs::write(self.store().root().join(task).join("plan.md"), text)?)
    }

    /// What the member `key` can take, `asked` the decisions the owner took lately.
    fn free_to(&self, key: &str, asked: &[DecisionId]) -> Outcome<String> {
        let roster = Roster::of(self.store())?;
        let co = self.co(key);
        let member = co.standing(&roster)?;
        Ok(co
            .free_rows(member, &asked.iter().copied().collect::<BTreeSet<_>>())?
            .to_string())
    }
}

/// A desk with a developer and an architect on the staff.
fn desk() -> Outcome<Desk> {
    let desk = Desk::open()?;
    desk.hire("dev-a", "developer", "claude")?;
    desk.hire("arch-a", "architect", "claude")?;
    Ok(desk)
}

/// Breaks: leave the hold or the wait out, and a row nobody can start is listed; list by the owner cell alone, and the
/// architect reads the developer's rows; show the whole label, and a line runs on; leave the id in the name, and it reads twice.
#[test]
fn the_rows_that_can_start_are_listed_for_their_role_alone() -> Outcome {
    let desk = desk()?;
    let task = &desk.task;
    desk.frees(
        task,
        &[
            (
                "**Oven: bake it anew** `[build]`. It is cold today. And more",
                "developer",
                "any",
                "open",
            ),
            ("Later. bake more", "developer", "after Oven", "open"),
            ("Held. bake less", "developer", "any", "parked (P-1)"),
            ("Gone. bake none", "developer", "any", "done (live)"),
        ],
    )?;
    assert_eq!(
        desk.free_to("dev-a", &[])?,
        format!(
            "Free for you, the one to take first at the top:\n- `co take {task} Oven`: Bake it anew. It is cold today."
        )
    );
    assert_eq!(desk.free_to("arch-a", &[])?, "No row is free for you now.");
    Ok(())
}

/// Breaks: list a row that names the reader, who has it already; or leave out whom a row names.
#[test]
fn a_row_that_names_another_is_listed_last_with_that_member() -> Outcome {
    let desk = desk()?.sharing();
    desk.hire("dev-b", "developer", "claude")?;
    let task = &desk.task;
    let plan = format!("{HEAD}| A. one | dev-b | a.rs | | open |\n| B. two | free (developer) | b.rs | | open |\n");
    fs::write(desk.store().root().join(task).join("plan.md"), plan)?;
    let first = "Free for you, the one to take first at the top:";
    let free = format!("- `co take {task} B`: Two");
    assert_eq!(desk.free_to("dev-b", &[])?, format!("{first}\n{free}"));
    assert_eq!(
        desk.free_to("dev-a", &[])?,
        format!("{first}\n{free}\n- `co take {task} A`: One (It names dev-b, who has not begun it.)")
    );
    Ok(())
}

/// Breaks: list the tasks by their ids, and the one done now comes behind the older; leave the decisions out, and the
/// row that cites one of them comes last.
#[test]
fn the_rows_the_owner_asked_for_lately_come_first_then_the_company_s_order() -> Outcome {
    let desk = desk()?;
    let (first, second) = (desk.task.clone(), desk.open_task("Another")?);
    desk.frees(
        &first,
        &[
            ("A. one", "developer", "any", "open"),
            ("B. two, P-0007", "developer", "any", "open"),
        ],
    )?;
    desk.frees(&second, &[("C. three, P-00071", "developer", "any", "open")])?;
    desk.write_to(
        &second,
        "manager",
        Moved {
            to: Orbit::Now,
            word: None,
        },
    )?;
    let taken = |asked: &[DecisionId]| -> Outcome<Vec<String>> {
        let list = desk.free_to("dev-a", asked)?;
        let ids = list
            .lines()
            .filter_map(|line| line.strip_prefix("- `co take ")?.split('`').next());
        Ok(ids.map(str::to_owned).collect())
    };
    let [a, b, c] = [format!("{first} A"), format!("{first} B"), format!("{second} C")];
    assert_eq!(taken(&[])?, [c.clone(), a.clone(), b.clone()]);
    assert_eq!(taken(&["P-0007".parse()?])?, [b, c, a]);
    Ok(())
}
