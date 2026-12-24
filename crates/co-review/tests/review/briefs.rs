//! What `co plan` tells the members a written row names, and to whom a row it frees goes.

use std::collections::BTreeSet;
use std::fs;

use co_core::{DecisionId, Limit, Never, StaffLimits};
use co_fixtures::member_name;
use co_review::plan::{HandFile, Planned};
use co_review::take::{Taker, Takes};
use co_store::roster::{Roster, Session};
use co_store::task::{Task, Tasks};

use crate::fixture::{Desk, Outcome};

/// A plan whose row A the developer owns.
const OWNED: &str = "| task | owner | files it owns |\n|---|---|---|\n\
| A. `next_owners` | dry-developer | `build/co/task.py` |\n";

/// `after` as a write of the plan that held `before`.
fn planned(before: &str, after: &str) -> Planned {
    Planned {
        file: HandFile::Plan,
        before: before.to_owned(),
        after: after.to_owned(),
    }
}

/// Breaks: compare a state's first word alone, and a bare `done` is named; name a state the write left as it was, and
/// each later write says it again; leave out the task's members, and a brief's reader is named; compare no owner with
/// the row before, and a note names the same member twice; read a closed row, and a finished one is named.
#[test]
fn a_write_names_the_rows_it_leaves_open_and_the_owners_no_brief_reaches() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-ring", "developer", "claude")?;
    desk.hire_as("developer", "dry-developer", "developer", "claude")?;
    let (task, roster) = (desk.store().load(&desk.task)?, Roster::of(desk.store())?);
    let head = "| task | owner | state |\n|---|---|---|\n| A. one | dry-developer | open |\n";
    let said = |before: &str, after: &str| planned(before, after).undone(&task, &roster);
    let row = |owner: &str, state: &str| format!("{head}| B. two | {owner} | {state} |\n");
    let open = |state: &str| said(&row("dry-developer", "open"), &row("dry-developer", state));
    let stays = "B stays open: write its state as `done` or `dropped` alone, and the rest into its text";
    for state in [
        "done (https://github.com/o/r/pull/1)",
        "Done: merged",
        "dropped, by P-1",
    ] {
        assert_eq!(open(state), [stays], "{state}");
    }
    for state in ["done", "dropped", "Done", "in review", "done-ish"] {
        assert_eq!(open(state), Vec::<String>::new(), "{state}");
    }
    let kept = row("dry-developer", "done: merged");
    assert_eq!(said(&kept, &kept.replace("two", "two, edited")), Vec::<String>::new());

    let off = "B names dev-ring, who is not on the task, so no brief reaches them: write `free (<role>)` for a take, or \
               ask the manager to `co assign` them";
    let named = row("dev-ring (its area)", "open");
    assert_eq!(said(head, &named), [off]);
    assert_eq!(said(&row("dry-developer", "open"), &named), [off]);
    assert_eq!(said(&named, &named.replace("two", "two, edited")), Vec::<String>::new());
    for owner in ["dry-developer", "free (developer)", "dry-developer; dev-ring reviews"] {
        assert_eq!(said(head, &row(owner, "open")), Vec::<String>::new(), "{owner}");
    }
    assert_eq!(said(head, &row("dev-ring", "done")), Vec::<String>::new());
    let discovery = Planned {
        file: HandFile::Discovery,
        ..planned(head, &named)
    };
    assert_eq!(discovery.undone(&task, &roster), Vec::<String>::new());
    Ok(())
}

/// An assignment briefs the member with its plan rows, and one before the plan says the part comes in it. Breaks: read no rows from plan.md, and an assigned member hears nothing of its row; name another member's
/// rows, and it reads the developer's.
#[test]
fn a_brief_with_no_rows_given_reads_the_members_rows_from_the_plan() -> Outcome {
    let desk = Desk::open()?;
    let co = desk.co("manager");
    let folder = desk.store().root().join(&desk.task);
    let brief = |part: &str| {
        format!(
            "{} Gate dry run: you are its developer. Intake: {}.\n{part}Answer in a line once you have started, or \
             say what blocks it.",
            desk.task,
            folder.join("intake.md").display()
        )
    };
    assert_eq!(
        co.brief(desk.id(), "local_peer", None)?,
        brief("Your part comes in the plan.\n")
    );
    fs::write(desk.path("plan.md"), OWNED)?;
    let rows = format!(
        "Your rows of {}:\n| A. `next_owners` | dry-developer | `build/co/task.py` |\n",
        folder.join("plan.md").display()
    );
    assert_eq!(co.brief(desk.id(), "local_developer", None)?, brief(&rows));
    assert_eq!(
        co.brief(desk.id(), "local_peer", None)?,
        brief("Your part comes in the plan.\n")
    );
    Ok(())
}

/// A free row naming no repo of a multi repo task is offered like any other, and its writer is told once to name the
/// ones it changes. Breaks: drop the line, and nobody says that its taker works in every repo; compare no row before,
/// and each later write says it again.
#[test]
fn a_free_row_naming_no_repo_of_a_multi_repo_task_is_told_to_its_writer_and_offered() -> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    desk.hire("dev-9", "developer", "claude")?;
    let task = desk.store().load(&desk.task)?;
    let roster = Roster::of(desk.store())?;
    let row = "| C. ring | free (developer) | `build/co/cli.py` |";
    let written = format!("{OWNED}{row}\n");
    let freed = planned(OWNED, &written).freed(&task, &roster, BTreeSet::new, &StaffLimits::default());
    let [one] = freed.as_slice() else {
        return Err(format!("{} rows freed, not one", freed.len()).into());
    };
    let takers = one.takers.as_ref().map_err(ToString::to_string)?;
    assert!(takers.iter().any(|member| member.name == "dev-9"), "{takers:?}");

    let said = |before: &str, after: &str| planned(before, after).undone(&task, &roster);
    let nowhere = format!(
        "C names none of the task's repositories in its files cell, so whoever takes it works in all of them ({}): name \
         the ones it changes",
        task.repos.join(", ")
    );
    assert_eq!(said(OWNED, &written), [nowhere]);
    let edited = written.replace("ring", "ring twice");
    assert_eq!(said(&written, &edited), Vec::<String>::new());
    let named = written.replace("`build", &format!("{}: `build", task.repos[0]));
    assert_eq!(said(OWNED, &named), Vec::<String>::new());
    Ok(())
}

/// A freed row is offered only to members co take accepts. Breaks: drop `take_refusal`, and an architect and a member of
/// another harness are offered a developer's row; read the recent asks on a write that frees nothing, and each such write
/// reads the ledger.
#[test]
fn a_freed_row_goes_to_the_members_co_take_accepts() -> Outcome {
    let desk = Desk::open()?;
    for (key, role, harness) in [
        ("dev-a", "developer", "claude"),
        ("dev-b", "developer", "claude"),
        ("arch-a", "architect", "claude"),
        ("neon-a", "developer", "kimi"),
    ] {
        desk.hire(key, role, harness)?;
    }
    let task = desk.store().load(&desk.task)?;
    let roster = Roster::of(desk.store())?;
    let row = "| C. ring | free (developer) | `build/co/cli.py` |";
    let asked = || BTreeSet::from(["P-0007".parse::<DecisionId>().unwrap_or_else(|e| panic!("{e}"))]);
    let freed = planned(OWNED, &format!("{OWNED}{row}\n")).freed(&task, &roster, asked, &StaffLimits::default());
    let [one] = freed.as_slice() else {
        return Err(format!("{} rows freed, not one", freed.len()).into());
    };
    let takers: Vec<&str> = one.takers.iter().flatten().map(|m| m.name.as_str()).collect();
    assert_eq!(takers, ["dev-a", "dev-b"]);
    assert!(one.asks.is_empty(), "the row cites no decision");
    let none = planned(OWNED, OWNED).freed(
        &task,
        &roster,
        || panic!("read with no row freed"),
        &StaffLimits::default(),
    );
    assert!(none.is_empty());
    Ok(())
}

/// Breaks: ask of a row that was done before the write, and an edit asks again; read the bare word alone, and the owner
/// of a row done with a note hears nothing; leave the takers' check out, and an owner is sent to a row `co take`
/// refuses it; leave the hold out, and it is sent to one nobody can start.
#[test]
fn a_row_closed_as_done_asks_its_owner_once_and_names_the_rows_free_for_it() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-a", "developer", "claude")?;
    desk.hire("arch-a", "architect", "claude")?;
    let task = desk.store().load(&desk.task)?;
    let roster = Roster::of(desk.store())?;
    let head = "| Part | Owner | State |\n|---|---|---|\n";
    let free = "| C. ring | free (developer) | open |\n";
    let plan = |a: &str, b: &str| format!("{head}| A. lock | dev-a | {a} |\n| B. shape | arch-a | {b} |\n{free}");
    let ended = |before: &str, after: &str| planned(before, after).ended(&task, &roster, &StaffLimits::default());
    let texts: Vec<String> = ended(&plan("open", "open"), &plan("done", "done"))
        .iter()
        .map(ToString::to_string)
        .collect();
    let asked = |row: &str| {
        format!(
            "row {row} done. Did you learn what the next one needs? `co memory propose`; nothing is a good answer. Clean \
             up: remove its worktrees, `cargo clean` each clone and each `--target-dir`."
        )
    };
    assert_eq!(texts, [format!("{} Free for you: C.", asked("A")), asked("B")]);
    let noted: Vec<String> = ended(&plan("open", "open"), &plan("done: merged", "open"))
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(noted, [format!("{} Free for you: C.", asked("A"))], "with a note");
    assert_eq!(
        ended(&plan("done: merged", "open"), &plan("done", "open")),
        [],
        "the note goes, and it was done before"
    );
    let held = |text: String| text.replace(free, "| C. ring | free (developer) | parked (P-1) |\n");
    let on_hold = ended(&held(plan("open", "open")), &held(plan("done", "open")));
    assert_eq!(
        on_hold.first().map(|ended| ended.free.len()),
        Some(0),
        "a row on hold is none to take"
    );
    for state in ["done", "dropped", "open, PR up"] {
        let (before, after) = (plan("done", "open"), plan("done", state).replace("lock", "the lock"));
        assert_eq!(ended(&before, &after).len(), usize::from(state == "done"), "{state}");
    }
    let shared = format!("{}| A. a later lock | dev-a | open |\n", plan("done", "open"));
    assert_eq!(
        ended(&shared, &shared),
        [],
        "an old done row beside an open one of its name"
    );
    Ok(())
}

/// Rows of one name are said once, by the write that adds one of them, while either is open.
#[test]
fn a_write_names_both_lines_of_the_rows_that_share_a_name() -> Outcome {
    let desk = Desk::open()?;
    let (task, roster) = (desk.store().load(&desk.task)?, Roster::of(desk.store())?);
    let said = |before: &str, after: &str| planned(before, after).undone(&task, &roster);
    let head = "| task | owner | state |\n|---|---|---|\n| **Waits: one per session** | dev-1 | done |\n";
    let both = format!("{head}| **Waits: the longest** | free (developer) | open |\n");
    assert_eq!(
        said(head, &both),
        [
            "rows share the name Waits: line 3 \"**Waits: one per session**\", line 4 \"**Waits: the longest**\". A free \
             one is offered to nobody until its label starts with another word"
        ]
    );
    assert_eq!(
        said(&both, &both.replace("longest", "ten longest")),
        Vec::<String>::new()
    );
    assert_eq!(said(head, &both.replace("open", "done")), Vec::<String>::new());
    Ok(())
}

/// Two free rows of one name are offered to nobody; once one is renamed, both are offered, and an edit after that offers
/// neither again.
#[test]
fn renaming_one_of_two_free_rows_of_a_name_offers_both() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-a", "developer", "claude")?;
    let (task, roster) = (desk.store().load(&desk.task)?, Roster::of(desk.store())?);
    let freed = |before: &str, after: &str| {
        let freed = planned(before, after).freed(&task, &roster, BTreeSet::new, &StaffLimits::default());
        freed.into_iter().map(|one| one.row.label).collect::<Vec<_>>()
    };
    let head = "| task | owner | state |\n|---|---|---|\n";
    let shared = format!("{head}| PR 1 one | free (developer) | open |\n| PR 2 two | free (developer) | open |\n");
    let renamed = shared.replace("PR 2", "PR2");
    assert_eq!(freed(head, &shared), Vec::<String>::new());
    assert_eq!(freed(&shared, &renamed), ["PR 1 one", "PR2 two"]);
    assert_eq!(
        freed(&renamed, &renamed.replace("one", "one, edited")),
        Vec::<String>::new()
    );
    Ok(())
}

/// A freed row of a repository a member never works on is offered to the others of its role, the member named with its
/// limit, and a take of it is refused with the same words.
///
/// Break: leave the limits out of `take_refusal`, and the row is offered to the limited member.
#[test]
fn a_freed_row_passes_over_a_member_whose_limits_keep_it_from_the_repository() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-a", "developer", "claude")?;
    desk.hire("dev-b", "developer", "claude")?;
    let task = desk.store().load(&desk.task)?;
    let roster = Roster::of(desk.store())?;
    let limits = StaffLimits {
        limits: vec![Limit {
            member: member_name("dev-b"),
            never: Never::Repos(vec![task.repos[0].parse()?]),
            reason: "a test".into(),
        }],
    };
    let line = "| C. ring | free (developer) | `build/co/cli.py` |";
    let freed = planned(OWNED, &format!("{OWNED}{line}\n")).freed(&task, &roster, BTreeSet::new, &limits);
    let [one] = freed.as_slice() else {
        return Err(format!("{} rows freed, not one", freed.len()).into());
    };
    let takers: Vec<&str> = one.takers.iter().flatten().map(|m| m.name.as_str()).collect();
    let words = format!("dev-b takes nothing on {} (a test)", task.repos[0]);
    assert_eq!(takers, ["dev-a"]);
    assert_eq!(
        one.passed_over.iter().map(ToString::to_string).collect::<Vec<_>>(),
        [words.as_str()]
    );
    let member = roster.member("dev-b").ok_or("dev-b is hired")?;
    let session = Session {
        id: member.session.clone(),
        claude: None,
    };
    let taker = Taker {
        member,
        session: &session,
        limits: &limits,
    };
    let refused = task.take_refusal(&taker, &one.row).ok_or("a refusal")?;
    assert!(refused.to_string().contains(&words), "{refused}");
    Ok(())
}

/// A freed row is not offered to a member that is off, nor named as passed over, and its take is refused, whether or
/// not the row names a repository.
///
/// Break: read the limits after the row's own refusal, and a row that names no repository says nothing of the limit.
#[test]
fn a_freed_row_never_reaches_a_member_that_is_off() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-a", "developer", "claude")?;
    desk.hire("dev-b", "developer", "claude")?;
    let task = desk.store().load(&desk.task)?;
    let roster = Roster::of(desk.store())?;
    let limits = StaffLimits {
        limits: vec![Limit {
            member: member_name("dev-b"),
            never: Never::Anything,
            reason: "a test".into(),
        }],
    };
    let line = "| C. ring | free (developer) | `build/co/cli.py` |";
    let freed = planned(OWNED, &format!("{OWNED}{line}\n")).freed(&task, &roster, BTreeSet::new, &limits);
    let [one] = freed.as_slice() else {
        return Err(format!("{} rows freed, not one", freed.len()).into());
    };
    let takers: Vec<&str> = one.takers.iter().flatten().map(|m| m.name.as_str()).collect();
    assert_eq!((takers, one.passed_over.len()), (vec!["dev-a"], 0));
    let member = roster.member("dev-b").ok_or("dev-b is hired")?;
    let session = Session {
        id: member.session.clone(),
        claude: None,
    };
    let bare = Task {
        repos: Vec::new(),
        ..task
    };
    let refused = bare
        .take_refusal(
            &Taker {
                member,
                session: &session,
                limits: &limits,
            },
            &one.row,
        )
        .ok_or("a refusal")?;
    assert!(
        refused.to_string().contains("dev-b takes nothing (a test)"),
        "{refused}"
    );
    Ok(())
}
