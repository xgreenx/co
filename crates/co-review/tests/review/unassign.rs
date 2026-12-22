//! test_task.py's Unassign, with the Take and test_gate.py cases that give a taken row back: the manager ends one
//! member's role on a running task, and the free cells of the rows it took come back in the same write.

use std::fs;

use co_core::{Assigned, PrLinked, PrSettled, StepTaken};
use co_fixtures::store::git;
use co_fixtures::tasks::URL;
use co_fixtures::{account, name, pr};
use co_store::index::Index;
use co_store::task::{Step, Tasks};

use crate::fixture::{Desk, Outcome, Refused, member};

/// test_an_unassigned_member_leaves_the_task_by_name_and_by_its_joined_conversation. Break: drop the append, and the
/// architect still holds its role.
#[test]
fn an_unassigned_member_leaves_the_task_by_name() -> Outcome {
    let desk = Desk::open()?;
    let (line, planned) = desk.co("manager").unassign(&desk.task, "dry-architect")?;
    assert_eq!(
        line,
        format!(
            "{}: dry-architect (local_architect) is no longer its architect",
            desk.task
        )
    );
    assert_eq!(planned.before, planned.after, "no row was taken");
    let task = desk.store().load(&desk.task)?;
    assert!(!task.members.contains_key("local_architect"));
    assert_eq!(task.role_of(&member("developer")), Some("developer"), "the others stay");
    let index = Index::of(desk.store())?;
    assert!(index.memberships(desk.store(), "dry-architect")?.is_empty());
    Ok(())
}

/// test_a_name_in_an_owner_cell_s_notes_owns_no_row. Break: match the name anywhere in the cell, and the unassign is
/// refused for K1, Moved and Begun.
#[test]
fn a_name_in_an_owner_cells_notes_owns_no_row() -> Outcome {
    let desk = Desk::open()?;
    let cells = [
        (
            "**K1. ",
            "dev-6 after K4, which also edits the index; peer dev-2; arch-3 and aud-3 review",
        ),
        (
            "**Moved. ",
            "rev-2; peer dev-2; arch-3 and aud-3 review; perf-3 the page count",
        ),
        (
            "**Begun. ",
            "rev-2 (lead-3, 2026-12-01 10:00Z: now, beside the menu's review); peer dev-2; aud-3 and lead-3 review",
        ),
        ("**K2. ", "dev-2; peer rev-2; aud-3 and lead-3 review"),
        ("**K3. ", "dev-1 (took; was free (developer))"),
    ];
    let rows: String = cells
        .iter()
        .map(|(label, owner)| format!("| {label}text | {} | open |\n", owner.replace("dev-2", "dry-architect")))
        .collect();
    let plan = format!("| row | owner | state |\n|---|---|---|\n{rows}");
    fs::write(desk.path("plan.md"), &plan)?;
    assert_eq!(
        desk.co("manager").unassign(&desk.task, "dry-architect").refused(),
        format!(
            "dry-architect owns the open rows K2 of {}'s plan.md; give them to another member or close them first.",
            desk.task
        )
    );
    fs::write(
        desk.path("plan.md"),
        plan.replace("| dry-architect; peer", "| rev-2; peer"),
    )?;
    desk.co("manager").unassign(&desk.task, "dry-architect")?;
    assert!(!desk.store().load(&desk.task)?.members.contains_key("local_architect"));
    Ok(())
}

/// test_an_owner_in_any_form_a_lead_writes_still_owns_the_row.
#[test]
fn an_owner_in_any_form_a_lead_writes_still_owns_the_row() -> Outcome {
    let desk = Desk::open()?;
    for cell in [
        "dev-4 and dry-architect",
        "dev-4/dry-architect",
        "`dry-architect`",
        "**dry-architect**",
        "@dry-architect",
        "2026-12-16 dry-architect",
        "dev-4, dry-architect (took); peer dev-1",
        "from 22:15Z dry-architect",
        concat!(pr!(493), " dry-architect"),
    ] {
        fs::write(
            desk.path("plan.md"),
            format!("| row | owner | state |\n|---|---|---|\n| A. x | {cell} | open |\n"),
        )?;
        let refused = desk.co("manager").unassign(&desk.task, "dry-architect").refused();
        assert!(
            refused.starts_with("dry-architect owns the open rows A of"),
            "{cell}: {refused}"
        );
    }
    Ok(())
}

/// test_only_the_manager_unassigns. Break: drop the manager check, and a team lead takes a member off its own task.
#[test]
fn only_the_manager_unassigns() -> Outcome {
    let desk = Desk::open()?;
    assert_eq!(
        desk.co("team-lead").unassign(&desk.task, "dry-architect").refused(),
        format!("this belongs to manager; this session is team-lead in {}.", desk.task)
    );
    assert_eq!(
        desk.store()
            .load(&desk.task)?
            .members
            .get("local_architect")
            .map(String::as_str),
        Some("architect")
    );
    Ok(())
}

/// test_a_name_not_on_the_task_the_manager_a_row_owner_an_unsettled_pr_s_opener_or_a_closed_task_is_refused. Breaks:
/// drop each check, and its case writes an `Unassigned`.
#[test]
fn a_stranger_the_manager_a_row_owner_an_unsettled_prs_opener_or_a_closed_task_is_refused() -> Outcome {
    let desk = Desk::open()?;
    let task = desk.task.clone();
    fs::write(
        desk.path("plan.md"),
        "| row | owner | state |\n|---|---|---|\n| A. the gate | dry-architect | open |\n\
         | B. docs | dry-peer | done |\n",
    )?;
    for (name, refusal) in [
        (
            "dry-stranger",
            format!(
                "'dry-stranger' names 0 members of {task}, not one: dry-architect (architect), dry-developer \
                 (developer), dry-peer (developer), dry-security-auditor (security-auditor), dry-team-lead \
                 (team-lead), local_manager (manager)"
            ),
        ),
        (
            "local_manager",
            format!("local_manager manages {task}: a handover moves the manager (co handover)."),
        ),
        (
            "dry-architect",
            format!(
                "dry-architect owns the open rows A of {task}'s plan.md; give them to another member or close them \
                 first."
            ),
        ),
        (
            "dry-developer",
            format!("dry-developer opened the unsettled {URL}; it leaves once that settles."),
        ),
    ] {
        assert_eq!(desk.co("manager").unassign(&task, name).refused(), refusal);
    }
    assert_eq!(desk.store().load(&task)?.members.len(), 6, "nothing written");
    desk.co("manager").unassign(&task, "dry-peer")?;
    desk.write_as(
        "manager",
        PrSettled {
            url: URL.into(),
            state: "merged".into(),
        },
    )?;
    desk.co("manager").unassign(&task, "local_developer")?;
    assert!(
        !desk.store().load(&task)?.members.contains_key("local_developer"),
        "a settled PR frees its opener"
    );
    desk.write_as(
        "manager",
        StepTaken {
            step: Step::Done.name().into(),
            note: "stopped: the owner stopped the pilot".into(),
        },
    )?;
    assert_eq!(
        desk.co("manager").unassign(&task, "dry-team-lead").refused(),
        format!("{task} is closed; its members stay as they were.")
    );
    Ok(())
}

/// Take's plan, for the rows an unassign gives back: A in the second repo, B in the company's.
const TAKEN: &str = concat!(
    "| row | owner | files | state |\n|---|---|---|---|\n\
| A. the gate | free (developer) | infra: secrets.tf | open |\n\
| B. the docs | free (developer) | ",
    name!(),
    ": docs/flow.md | open |\n"
);

/// The staffed task on two repos, `TAKEN` written, and dev-9 a standing developer.
fn taken() -> Outcome<Desk> {
    let desk = Desk::open()?.with_second_repo()?;
    fs::write(desk.path("plan.md"), TAKEN)?;
    desk.hire("dev-9", "developer", "claude")?;
    Ok(desk)
}

/// test_unassign_puts_the_free_cell_back_and_ends_the_role_in_one_write: a closed row keeps who did it. Break: drop
/// the restore, and the taker's own row refuses its unassign.
#[test]
fn unassign_puts_the_free_cell_back_and_ends_the_role() -> Outcome {
    let desk = taken()?;
    desk.co("dev-9").take(&desk.task, "A")?;
    desk.co("dev-9").take(&desk.task, "B")?;
    let done = desk.file("plan.md").replace(
        concat!(
            "| B. the docs | dev-9 (took; was free (developer)) | ",
            name!(),
            ": docs/flow.md | open |"
        ),
        concat!(
            "| B. the docs | dev-9 (took; was free (developer)) | ",
            name!(),
            ": docs/flow.md | done |"
        ),
    );
    fs::write(desk.path("plan.md"), done)?;
    let (_, planned) = desk.co("manager").unassign(&desk.task, "dev-9")?;
    let plan = desk.file("plan.md");
    assert!(plan.contains("| A. the gate | free (developer) | infra: secrets.tf | open |"));
    assert!(
        plan.contains(concat!(
            "| B. the docs | dev-9 (took; was free (developer)) | ",
            name!(),
            ": docs/flow.md | done |"
        )),
        "a closed row keeps who did it"
    );
    assert_eq!(planned.after, plan);
    let task = desk.store().load(&desk.task)?;
    assert!(!task.members.contains_key("local_dev-9"));
    Ok(())
}

/// test_a_refused_unassign_leaves_the_taken_cell. Break: land the restore in its own write before the checks, and the
/// refusal frees the row anyway.
#[test]
fn a_refused_unassign_leaves_the_taken_cell() -> Outcome {
    let desk = taken()?;
    desk.co("dev-9").take(&desk.task, "A")?;
    let twelve = URL.replace("/pull/9", "/pull/12");
    desk.write_as(
        "dev-9",
        PrLinked {
            url: twelve.clone(),
            author: String::new(),
        },
    )?;
    assert_eq!(
        desk.co("manager").unassign(&desk.task, "dev-9").refused(),
        format!("dev-9 opened the unsettled {twelve}; it leaves once that settles.")
    );
    assert!(
        desk.file("plan.md")
            .contains("| A. the gate | dev-9 (took; was free (developer))")
    );
    Ok(())
}

/// test_a_member_known_by_another_name_takes_under_that_name: an unassign by the task's name gives the row back.
#[test]
fn an_unassign_by_the_tasks_name_gives_the_row_back() -> Outcome {
    let desk = taken()?;
    desk.write_as(
        "manager",
        Assigned {
            role: "developer".into(),
            member: "local_dev-9".into(),
            name: "bob-dev".into(),
            repo: None,
            reviews: String::new(),
        },
    )?;
    desk.co("dev-9").take(&desk.task, "A")?;
    desk.co("manager").unassign(&desk.task, "bob-dev")?;
    assert!(
        desk.file("plan.md")
            .contains("| A. the gate | free (developer) | infra: secrets.tf | open |")
    );
    Ok(())
}

/// test_gate.py's header and rows A and B, which `co plan` writes before the take an unassign undoes.
const COMMITTED: &str = concat!(
    "| task | owner | files it owns | state |\n|---|---|---|---|\n\
| A. ci | free (developer) | parser: ci | open |\n\
| B. docs | dry-developer | ",
    account!(),
    "/",
    name!(),
    ": docs | open |\n"
);

/// test_gate.py's `Committed` setup: the task on its branch, `COMMITTED` written by the manager's `co plan`, and row
/// A taken by dev-9.
fn committed() -> Outcome<Desk> {
    let desk = Desk::committed()?;
    desk.co("manager")
        .plan(&desk.rewrite(co_review::plan::HandFile::Plan, COMMITTED, None))?;
    desk.hire("dev-9", "developer", "claude")?;
    desk.co("dev-9").take(&desk.task, "A")?;
    Ok(desk)
}

/// test_a_take_and_its_unassign_count_as_the_plan_co_last_wrote, and test_unassign_puts_the_free_cell_back_and_ends_
/// the_role_in_one_write: the restore and the `Unassigned` land in one commit, written as `co plan`'s. Breaks: write
/// the plan under another kind, and the committed plan keeps the taken cell; land the restore in its own write, and
/// the unassign makes two commits.
#[test]
fn an_unassign_counts_as_the_plan_co_last_wrote_in_one_commit() -> Outcome {
    let desk = committed()?;
    let root = desk.store().root().to_owned();
    let count = || git(&root, &["rev-list", "--count", "HEAD"]).trim().parse::<u32>();
    let before = count()?;
    desk.co("manager").unassign(&desk.task, "dev-9")?;
    assert_eq!(count()?, before + 1);
    assert!(desk.planned()?.contains("| A. ci | free (developer) |"));
    Ok(())
}

/// test_an_unassign_restores_rows_only_from_the_plan_co_last_wrote: the restore commits plan.md as co's plan, so it
/// refuses while the file reads otherwise, in another row or the header. Break: restore from the file alone, and the
/// hand edit becomes the plan.
#[test]
fn an_unassign_restores_rows_only_from_the_plan_co_last_wrote() -> Outcome {
    let desk = committed()?;
    let taken = desk.file("plan.md");
    for (name, text, refused) in [
        (
            "another row's owner",
            taken.replace("| B. docs | dry-developer |", "| B. docs | dev-9 |"),
            "rows B",
        ),
        (
            "swapped header names",
            taken.replace("| files it owns | state |", "| state | files it owns |"),
            "the text",
        ),
    ] {
        fs::write(desk.path("plan.md"), &text)?;
        let said = desk.co("manager").unassign(&desk.task, "dev-9").refused();
        assert!(
            said.starts_with(&format!("{refused} of {}'s plan.md read", desk.task)),
            "{name}: {said}"
        );
        assert_eq!(desk.planned()?, taken, "{name}");
    }
    Ok(())
}
