//! The free rows a member can take now, over all open tasks.

use std::fs;

use co_core::{
    Moved,
    Orbit,
    PrLinked,
    PrOutside,
    PrRow,
    RowMoved,
};
use co_fixtures::{
    orders::Orders as _,
    pr,
    tasks::pull,
};
use co_review::{
    at_rest::Moves,
    company::Took,
};
use co_store::{
    order::Subtask,
    roster::{
        Change,
        Roster,
    },
};
use jiff::Timestamp;

use crate::fixture::{
    Desk,
    Outcome,
    Refused as _,
    also,
};

/// The head of a plan's table.
const HEAD: &str =
    "| row | owner | files | after | state | points |\n|---|---|---|---|---|---|\n";

impl Desk {
    /// Writes the plan of `task`: each of `rows` its label, role, the rows it waits for and state.
    fn frees(&self, task: &str, rows: &[(&str, &str, &str, &str)]) -> Outcome {
        let mut text = HEAD.to_owned();
        for (label, role, after, state) in rows {
            text += &format!(
                "| {label} | free ({role}) | docs/flow.md | {after} | {state} | 1 |\n"
            );
        }
        Ok(fs::write(
            self.store().root().join(task).join("plan.md"),
            text,
        )?)
    }

    /// What the member `key` can take.
    fn free_to(&self, key: &str) -> Outcome<String> {
        let roster = Roster::of(self.store())?;
        let co = self.co(key);
        let member = co.standing(&roster)?;
        Ok(co.free_rows(member, &Moves::default())?.to_string())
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
            ("Later. bake more", "developer", "Oven", "open"),
            ("Held. bake less", "developer", "any", "held (P-1)"),
            ("Gone. bake none", "developer", "any", "done (live)"),
        ],
    )?;
    assert_eq!(
        desk.free_to("dev-a")?,
        format!(
            "Free for you, the one to take first at the top:\n- `co take {task} Oven`: Bake it anew. It is cold today."
        )
    );
    assert_eq!(desk.free_to("arch-a")?, "No row is free for you now.");
    Ok(())
}

/// Break: list it in its place, and whoever asked at a row that nobody has waits for all the others.
#[test]
fn a_row_that_an_ask_waits_at_is_listed_first() -> Outcome {
    let desk = desk()?;
    let task = &desk.task;
    let rows = ["Oven", "Till", "Menu"].map(|row| (row, "developer", "any", "open"));
    desk.frees(task, &rows)?;
    let listed = |desk: &Desk| -> Outcome<Vec<usize>> {
        let said = desk.free_to("dev-a")?;
        let at = ["Oven", "Till", "Menu"].map(|row| said.find(&format!("{task} {row}`")));
        Ok(at.into_iter().collect::<Option<_>>().ok_or("each row")?)
    };
    assert!(listed(&desk)?.is_sorted(), "as the plan has them");
    let till = Subtask {
        task: task.parse()?,
        row: "Till".to_owned(),
    };
    desk.questions.0.replace(Some(Vec::new()));
    desk.questions.3.borrow_mut().insert(till);
    let at = listed(&desk)?;
    assert!(at[1] < at[0] && at[0] < at[2], "{at:?}");
    Ok(())
}

/// Breaks: list a row that has no steps where the company asks for them, or keep it back where it does not; give one along
/// with a take of another.
#[test]
fn a_row_without_steps_is_listed_only_where_nobody_asks_for_them() -> Outcome {
    let rows = [
        ("Oven: bake it", "developer", "any", "open"),
        ("Rack: cool it", "developer", "any", "open"),
        ("Bell: ring it", "developer", "any", "open"),
    ];
    let steps = |desk: &Desk, rows: &[&str]| -> Outcome {
        let line = |row: &&str| {
            format!(
                "{{\"at\":\"2026-07-01T10:00:00+00:00\",\"session\":\"local_lead\",\"row\":\"{row}\",\"kind\":\"written\",\
                 \"steps\":[\"see it\"]}}\n"
            )
        };
        Ok(fs::write(
            desk.path("steps.jsonl"),
            rows.iter().map(line).collect::<String>(),
        )?)
    };
    let listed = |desk: &Desk| -> Outcome<Vec<bool>> {
        let free = desk.free_to("dev-a")?;
        Ok(["Oven`", "Rack`", "Bell`"]
            .map(|row| free.contains(row))
            .to_vec())
    };
    let calm = desk()?;
    calm.frees(&calm.task, &rows)?;
    assert_eq!(listed(&calm)?, [true, true, true]);

    let asking = desk()?.asking_steps();
    asking.frees(&asking.task, &rows)?;
    assert_eq!(listed(&asking)?, [false, false, false]);
    steps(&asking, &["Oven", "Rack"])?;
    assert_eq!(listed(&asking)?, [true, true, false]);
    let took = asking.co("dev-a").take(&asking.task.parse()?, "Oven")?;
    assert!(
        took.joined.iter().all(|row| row.id() != "Bell"),
        "{:?}",
        took.joined
    );
    Ok(())
}

/// A free row that waits for another is given by no take, and neither list names it until that one ended.
/// Break: list what is free by its owner cell alone after a refused take, and it names a row that a take refuses.
#[test]
fn a_row_that_waits_is_neither_listed_nor_taken_until_its_need_has_come() -> Outcome {
    let desk = desk()?;
    let task = &desk.task;
    let rows = |oven| {
        let mill = ("Mill. grind", "architect", "any", "open");
        let oven = ("Oven. bake it", "developer", "any", oven);
        desk.frees(
            task,
            &[
                mill,
                oven,
                ("Later. bake more", "developer", "Oven", "open"),
            ],
        )
    };
    let refused = || desk.co("dev-a").take(desk.id(), "Mill").refused();
    rows("held (P-1)")?;
    assert!(
        refused().ends_with(&format!("\nNo row of {task} is free for a developer.")),
        "{}",
        refused()
    );
    assert_eq!(desk.free_to("dev-a")?, "No row is free for you now.");
    assert_eq!(
        desk.co("dev-a").take(desk.id(), "Later").refused(),
        format!("row Later of {task} waits for `Oven`.")
    );

    rows("done (live)")?;
    let listed = format!(
        "\nFree for a developer in {task}:\n- co take {task} Later: Later. bake more"
    );
    assert!(refused().ends_with(&listed), "{}", refused());
    assert_eq!(
        desk.free_to("dev-a")?,
        format!(
            "Free for you, the one to take first at the top:\n- `co take {task} Later`: Bake more"
        )
    );
    desk.co("dev-a").take(desk.id(), also("Later"))?;
    Ok(())
}

/// Breaks: list a row that names the reader, who has it already; or leave out whom a row names.
#[test]
fn a_row_that_names_another_is_listed_last_with_that_member() -> Outcome {
    let desk = desk()?.sharing();
    desk.hire("dev-b", "developer", "claude")?;
    let task = &desk.task;
    let plan = format!(
        "{HEAD}| A. one | dev-b | a.rs | | open | 1 |\n| B. two | free (developer) | b.rs | | open | 1 |\n"
    );
    fs::write(desk.store().root().join(task).join("plan.md"), plan)?;
    let first = "Free for you, the one to take first at the top:";
    let free = format!("- `co take {task} B`: Two");
    assert_eq!(
        desk.free_to("dev-b")?,
        "No row is free for you now.",
        "it has its own"
    );
    assert_eq!(
        desk.free_to("dev-a")?,
        format!(
            "{first}\n{free}\n- `co take {task} A`: One (It names dev-b, who has not begun it.)"
        )
    );
    Ok(())
}

/// Breaks: list the tasks by their ids, and the one done now comes behind the older; or go by the orbits still once the
/// order of the tasks was written.
#[test]
fn free_rows_go_by_the_orbits_till_the_tasks_have_an_order() -> Outcome {
    let desk = desk()?;
    let (first, second) = (desk.task.clone(), desk.open_task("Another")?);
    desk.frees(
        &first,
        &[
            ("A. one", "developer", "any", "open"),
            ("B. two", "developer", "any", "open"),
        ],
    )?;
    desk.frees(&second, &[("C. three", "developer", "any", "open")])?;
    desk.write_to(
        &second,
        "manager",
        Moved {
            to: Orbit::Now,
            word: None,
        },
    )?;
    let taken = || -> Outcome<Vec<String>> {
        let list = desk.free_to("dev-a")?;
        let ids = list
            .lines()
            .filter_map(|line| line.strip_prefix("- `co take ")?.split('`').next());
        Ok(ids.map(str::to_owned).collect())
    };
    let [a, b, c] = [
        format!("{first} A"),
        format!("{first} B"),
        format!("{second} C"),
    ];
    assert_eq!(taken()?, [c.clone(), a.clone(), b.clone()]);

    desk.store().order_tasks(&[&first, &second]);
    assert_eq!(taken()?, [a, b, c]);
    Ok(())
}

/// Before the first order of a task, the places that moves gave its rows hold. Break: leave them as the plan has them.
#[test]
fn a_row_moved_to_an_orbit_is_listed_by_it() -> Outcome {
    let desk = desk()?;
    let rows = ["Last. one", "Plain. two", "First. three"]
        .map(|label| (label, "developer", "any", "open"));
    desk.frees(&desk.task, &rows)?;
    for (row, to) in [("Last", Orbit::Later), ("First", Orbit::Now)] {
        let moved = RowMoved {
            row: row.to_owned(),
            to: Some(to),
            word: None,
        };
        desk.write_as("manager", moved)?;
    }
    let list = desk.free_to("dev-a")?;
    let at = ["First`", "Plain`", "Last`"].map(|row| list.find(row));
    assert!(at.iter().all(Option::is_some) && at.is_sorted(), "{list}");
    Ok(())
}

/// A free row that a request is open for, which nobody holds, is ready: it is offered and taken, and its taker goes on
/// in the request. Break: count the requests of a row nobody holds, and the row is in review with nobody on it.
#[test]
fn a_free_row_with_an_open_request_is_offered_and_taken() -> Outcome {
    let desk = desk()?;
    let task = &desk.task;
    desk.frees(task, &[("Oven. bake it", "developer", "any", "open")])?;
    let url = pull(pr!(21));
    let link = PrLinked {
        url: url.clone().into(),
        author: String::new(),
    };
    desk.write_as("arch-a", link)?;
    desk.write_as(
        "arch-a",
        PrRow {
            url: url.into(),
            row: "Oven".into(),
            beside: Vec::new(),
        },
    )?;
    let free = format!(
        "Free for you, the one to take first at the top:\n- `co take {task} Oven`: Bake it"
    );
    assert_eq!(desk.free_to("dev-a")?, free);
    let Took { row, .. } = desk.co("dev-a").take(desk.id(), "Oven")?;
    assert_eq!(row.owner, "dev-a (took; was free (developer))");
    Ok(())
}

/// Breaks: hold the review of a request from outside with the products' work; let one go on whose opener is not known, or
/// that changes files; or let one past a stop of every turn.
#[test]
fn a_stop_leaves_the_review_of_a_request_from_outside_to_be_taken() -> Outcome {
    let row = |id: &str, link: &str, files: &str| {
        format!(
            "| {id}: the review of {link} | free (developer) | {files} | any | open | 1 |\n"
        )
    };
    let link = |n: u8| format!("https://github.com/ada/engine/pull/{n}");
    let rows = [
        row("Theirs", &link(1), &format!("review {}", link(1))),
        row("Unknown", &link(2), &format!("review {}", link(2))),
        row("Builds", &link(1), "ada/engine: src/a.rs"),
    ];
    let held = |except: &[&str]| -> Outcome<Desk> {
        let desk = desk()?;
        fs::write(desk.path("plan.md"), format!("{HEAD}{}", rows.concat()))?;
        let outside = PrOutside {
            url: pull(&link(1)),
            author: "grace".to_owned(),
        };
        desk.write_as("local_lead", outside)?;
        desk.staff(Change::Held {
            at: "2026-07-01T10:00:00Z".parse::<Timestamp>()?.into(),
            entry: "u-1".to_owned(),
            words: "stop".to_owned(),
            except: except.iter().map(|&name| name.to_owned()).collect(),
        })?;
        Ok(desk)
    };

    let some = held(&["T-0999"])?;
    let free = some.free_to("dev-a")?;
    assert_eq!(
        ["Theirs`", "Unknown`", "Builds`"].map(|row| free.contains(row)),
        [true, false, false],
        "{free}"
    );
    let task = some.task.parse()?;
    assert!(some.co("dev-a").take(&task, "Unknown").is_err());
    assert!(some.co("dev-a").take(&task, "Builds").is_err());
    assert_eq!(some.co("dev-a").take(&task, "Theirs")?.row.id(), "Theirs");

    let all = held(&[])?;
    assert_eq!(all.free_to("dev-a")?, "No row is free for you now.");
    Ok(())
}
