//! What `co` counts of a plan's split: its longest chain, the rows too large, the files that rows share, and who is
//! free for what can start.

use std::fs;

use co_fixtures::tasks::REPO;
use co_review::split::{
    Ready,
    Split,
};

use crate::fixture::{
    Desk,
    Outcome,
};

/// A row of a plan: its id, its owner, its points, its file and what it waits for.
type Line<'a> = (&'a str, &'a str, &'a str, &'a str, &'a str);

/// The owner cell of a free row.
const FREE: &str = "free (developer)";
/// The owner cell of a row that dev-a began.
const OWN: &str = "dev-a (took; was free (developer))";

impl Desk {
    /// Two developers and an architect, each of whom may hold five points.
    fn staffed() -> Outcome<Desk> {
        let desk = Desk::open()?.allowing(5);
        for (key, role) in [
            ("dev-a", "developer"),
            ("dev-b", "developer"),
            ("arch-a", "architect"),
        ] {
            desk.hire(key, role, "claude")?;
        }
        Ok(desk)
    }

    /// The split of the task with a plan of `rows`, which nothing writes.
    fn split(&self, rows: &[Line<'_>]) -> Outcome<Split> {
        let mut plan = "| row | owner | points | files | after | state |\n|---|---|---|---|---|---|\n".to_owned();
        for (id, owner, points, files, after) in rows {
            plan += &format!(
                "| {id}. bake | {owner} | {points} | {files} | {after} | open |\n"
            );
        }
        let before = fs::read_to_string(self.path("plan.md")).ok();
        let split = self.co("dev-a").split_of(self.id(), &plan)?;
        assert_eq!(fs::read_to_string(self.path("plan.md")).ok(), before);
        Ok(split)
    }
}

/// Breaks: count rows and not points, and the three small ones win; count a row without points as none; or take the
/// chain's first row off.
#[test]
fn the_longest_chain_is_the_one_of_the_most_points() -> Outcome {
    let split = Desk::staffed()?.split(&[
        ("Dough", FREE, "1", "a.rs", "any"),
        ("Rise", FREE, "", "b.rs", "Dough"),
        ("Glaze", FREE, "1", "c.rs", "Rise"),
        ("Oven", FREE, "5", "d.rs", "any"),
        ("Bake", FREE, "3", "e.rs", "Oven, Dough"),
    ])?;
    assert_eq!(
        (split.chain, split.longest),
        (vec!["Oven".to_owned(), "Bake".to_owned()], 8)
    );
    assert_eq!(split.points, 11);
    Ok(())
}

/// Breaks: follow a ring without an end, and the count never returns; leave the ring's rows in the chain; or take what
/// waits for a ring for a part of it.
#[test]
fn a_ring_is_named_and_an_unknown_name_adds_nothing() -> Outcome {
    let split = Desk::staffed()?.split(&[
        ("Egg", FREE, "5", "a.rs", "Hen"),
        ("Hen", FREE, "5", "a.rs", "Egg"),
        ("Self", FREE, "5", "b.rs", "Self"),
        ("Chick", FREE, "1", "c.rs", "Egg"),
        ("Lost", FREE, "2", "d.rs", "Nowhere"),
    ])?;
    assert_eq!(split.ring, ["Egg", "Hen", "Self"]);
    assert_eq!((split.chain, split.longest), (vec!["Lost".to_owned()], 2));
    assert!(split.ready.is_empty(), "{:?}", split.ready);
    assert!(split.shared.is_empty(), "{:?}", split.shared);
    Ok(())
}

/// Breaks: name rows that wait for each other over a third one; compare the names alone, and the glob holds nothing;
/// take the repository's name for a file; or compare paths without their repository.
#[test]
fn a_file_is_shared_by_rows_that_can_run_at_the_same_time() -> Outcome {
    let here = |files: &str| format!("{REPO}: {files}");
    let [mix, rest, knead, menu] = [
        "`src/bowl.rs`, `src/menu.rs`",
        "`src/rest.rs`",
        "`src/bowl.rs`",
        "`src/m*.rs`",
    ]
    .map(here);
    let split = Desk::staffed()?.split(&[
        ("Mix", FREE, "1", &mix, "any"),
        ("Rest", FREE, "1", &rest, "Mix"),
        ("Knead", FREE, "1", &knead, "Rest"),
        ("Menu", FREE, "1", &menu, "any"),
        ("Label", FREE, "1", REPO, "any"),
        (
            "Page",
            FREE,
            "1",
            "acme/widget: `src/menu.rs`, `src/bowl.rs`",
            "any",
        ),
    ])?;
    let shared: Vec<(&str, Vec<&str>)> = split
        .shared
        .iter()
        .map(|(file, rows)| (file.as_str(), rows.iter().map(String::as_str).collect()))
        .collect();
    assert_eq!(shared, [("src/menu.rs", vec!["Mix", "Menu"])]);
    Ok(())
}

/// Breaks: count a member at work or one of another role as free; count a row that waits or is begun as ready; or let a
/// row of exactly the allowance pass for one over it.
#[test]
fn what_is_ready_stands_against_who_is_free_for_it() -> Outcome {
    let split = Desk::staffed()?.split(&[
        ("Mix", OWN, "1", "a.rs", "any"),
        ("Oven", FREE, "5", "b.rs", "any"),
        ("Range", FREE, "8", "c.rs", "any"),
        ("Bake", FREE, "1", "d.rs", "Mix"),
        ("Plan", "free (architect)", "1", "e.rs", "Mix"),
    ])?;
    let developer = Ready {
        rows: vec!["Oven".to_owned(), "Range".to_owned()],
        members: vec!["dev-b".to_owned()],
    };
    assert_eq!(split.ready, [("developer".to_owned(), developer)].into());
    assert_eq!(split.over, [("Range".to_owned(), 8)]);
    Ok(())
}

/// Breaks: leave a member whose only row waits for an answer out of who is free; or count one whose question names no row,
/// or whose run goes on, which `co take` refuses too.
#[test]
fn a_member_whose_row_waits_is_free_for_what_is_ready() -> Outcome {
    let desk = Desk::staffed()?;
    let rows = [
        ("Mix", OWN, "1", "a.rs", "any"),
        ("Oven", FREE, "5", "b.rs", "any"),
    ];
    desk.asks_for("dev-a", Some("Mix"))?;
    assert_eq!(
        desk.split(&rows)?.ready["developer"].members,
        ["dev-a", "dev-b"]
    );
    desk.asks_for("dev-a", None)?;
    assert_eq!(desk.split(&rows)?.ready["developer"].members, ["dev-b"]);
    desk.runs_for("dev-a", Some("Mix"))?;
    assert_eq!(desk.split(&rows)?.ready["developer"].members, ["dev-b"]);
    Ok(())
}

/// Break: leave out the check for a count that says nothing, and a small plan reads five lines; or name each of many files.
#[test]
fn each_count_that_says_something_has_its_line() -> Outcome {
    let desk = Desk::staffed()?;
    let split = desk.split(&[
        ("Mix", FREE, "8", "a.rs", "any"),
        ("Oven", FREE, "1", "a.rs", "any"),
        ("Egg", FREE, "1", "b.rs", "Hen"),
        ("Hen", FREE, "1", "c.rs", "Egg"),
    ])?;
    assert_eq!(
        split.to_string(),
        "- The longest chain holds 8 of 11 points: Mix\n\
         - These wait for each other in a ring, so none can start: Egg, Hen\n\
         - More points than a member may hold: Mix (8)\n\
         - Rows that can run at the same time own the same file: `a.rs` (Mix, Oven)\n\
         - Ready for the role developer: 2 (Mix, Oven), free members: 2 (dev-a, dev-b)\n"
    );
    let small = desk.split(&[("Mix", OWN, "1", "a.rs", "any")])?;
    assert_eq!(
        small.to_string(),
        "- The longest chain holds 1 of 1 points: Mix\n"
    );
    let files = "a.rs, b.rs, c.rs, d.rs, e.rs, f.rs, g.rs";
    let many = desk.split(&[
        ("Mix", FREE, "1", files, "any"),
        ("Oven", FREE, "1", files, "any"),
    ])?;
    let many = many.to_string();
    assert!(many.contains("`e.rs` (Mix, Oven) and 2 more\n"), "{many}");
    Ok(())
}
