//! The free rows a member can take now, over all open tasks.

use std::collections::BTreeSet;
use std::fs;

use co_core::{DecisionId, Moved, Orbit, PrLinked, PrRow, PrSettled, PrState};
use co_fixtures::pr;
use co_fixtures::tasks::pull;
use co_store::roster::Roster;

use crate::fixture::{Desk, Outcome, Refused as _};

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

/// A free row that a request is open for is in review: nobody is offered it or takes it until the request is closed.
/// Breaks: offer or take a free row by its wait alone, and the row is begun a second time beside its request.
#[test]
fn a_free_row_with_an_open_request_is_neither_offered_nor_taken() -> Outcome {
    let desk = desk()?;
    let task = &desk.task;
    desk.frees(task, &[("Oven. bake it", "developer", "any", "open")])?;
    let url = pull(pr!(21));
    let link = PrLinked {
        url: url.clone(),
        author: String::new(),
    };
    desk.write_as("arch-a", link)?;
    desk.write_as(
        "arch-a",
        PrRow {
            url: url.clone(),
            row: "Oven".into(),
        },
    )?;
    assert_eq!(desk.free_to("dev-a", &[])?, "No row is free for you now.");
    let refused = desk.co("dev-a").take(desk.id(), "Oven").refused();
    assert_eq!(refused, format!("row Oven of {task} is in review in {url}."));
    let state = PrState::Closed;
    desk.write_as("manager", PrSettled { url, state })?;
    let free = format!("Free for you, the one to take first at the top:\n- `co take {task} Oven`: Bake it");
    assert_eq!(desk.free_to("dev-a", &[])?, free);
    Ok(())
}
