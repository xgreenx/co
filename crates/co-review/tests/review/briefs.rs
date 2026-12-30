//! What `co plan` tells the members a written row names, and to whom a row it frees goes.

use std::{
    fs,
    slice,
};

use co_core::{
    Limit,
    Never,
    ReposAdded,
    StaffLimits,
};
use co_fixtures::member_name;
use co_messages::{
    envelope::{
        AnsweredBy,
        Kind,
    },
    msg::acted::AskedAct,
};
use co_review::{
    plan::{
        Brief,
        Freed,
        HandFile,
        Planned,
    },
    take::{
        Taker,
        Takes,
    },
};
use co_store::{
    Plan,
    order::Subtask,
    roster::{
        Roster,
        Session,
    },
    task::{
        Task,
        Tasks,
    },
};

use crate::fixture::{
    Desk,
    Outcome,
    SECOND_REPO,
};

/// A plan whose row A the developer owns.
const OWNED: &str = "| task | owner | files it owns |\n|---|---|---|\n\
| A. `next_owners` | dry-developer | `build/co/task.py` |\n";

/// `after` as a write of the plan that held `before`.
fn planned(before: &str, after: &str) -> Planned {
    Planned {
        file: HandFile::Plan,
        before: before.to_owned(),
        after: after.to_owned(),
        owes: Vec::new(),
        lost: Vec::new(),
    }
}

/// The offer of a task's free row.
trait Frees {
    /// The offer of the row `line` of its plan to `roster`.
    fn free(
        &self,
        line: &str,
        roster: &Roster,
        limits: &StaffLimits,
    ) -> Result<Freed, String>;
}

impl Frees for Task {
    fn free(
        &self,
        line: &str,
        roster: &Roster,
        limits: &StaffLimits,
    ) -> Result<Freed, String> {
        let rows = Plan::from(format!("{OWNED}{line}\n").as_str()).open_rows();
        let row = rows.into_iter().next_back().ok_or("no row")?;
        Freed::of(row, self, roster, limits)
            .ok_or_else(|| "the row is not free".to_owned())
    }
}

/// Breaks: call a row open whose state has a note behind `dropped`; leave out the task's members, and a brief's reader is named; compare no owner with
/// the row before, and a note names the same member twice; read a closed row, and a finished one is named.
#[test]
fn a_write_names_the_owners_no_brief_reaches() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-ring", "developer", "claude")?;
    desk.hire_as("developer", "dry-developer", "developer", "claude")?;
    let (task, roster) = (desk.store().load(&desk.task)?, Roster::of(desk.store())?);
    let head =
        "| task | owner | state |\n|---|---|---|\n| A. one | dry-developer | open |\n";
    let said = |before: &str, after: &str| planned(before, after).undone(&task, &roster);
    let row =
        |owner: &str, state: &str| format!("{head}| B. two | {owner} | {state} |\n");
    let open =
        |state: &str| said(&row("dry-developer", "open"), &row("dry-developer", state));
    for state in ["done", "dropped", "waiting", "dropped (by P-1)"] {
        assert_eq!(open(state), Vec::<String>::new(), "{state}");
    }

    let off = "B names dev-ring, who is not on the task, so no brief reaches them: write `free (<role>)` for a take, or \
               ask the manager to `co assign` them";
    let named = row("dev-ring (its area)", "open");
    assert_eq!(said(head, &named), [off]);
    assert_eq!(said(&row("dry-developer", "open"), &named), [off]);
    assert_eq!(
        said(&named, &named.replace("two", "two, edited")),
        Vec::<String>::new()
    );
    for owner in [
        "dry-developer",
        "free (developer)",
        "dry-developer; dev-ring reviews",
    ] {
        assert_eq!(
            said(head, &row(owner, "open")),
            Vec::<String>::new(),
            "{owner}"
        );
    }
    assert_eq!(said(head, &row("dev-ring", "done")), Vec::<String>::new());
    let discovery = Planned {
        file: HandFile::Discovery,
        ..planned(head, &named)
    };
    assert_eq!(discovery.undone(&task, &roster), Vec::<String>::new());
    Ok(())
}

/// An assignment briefs the member with its plan rows, which its takes answer, and one before the plan says the part comes in it.
/// Breaks: read no rows from plan.md, and an assigned member hears nothing of its row; name another member's rows, and it
/// reads the developer's; ask for words where `co` sees the take; or ask for the take of a row that waits.
#[test]
fn a_brief_with_no_rows_given_reads_the_members_rows_from_the_plan() -> Outcome {
    let desk = Desk::open()?;
    let co = desk.co("manager");
    let folder = desk.store().root().join(&desk.task);
    let words = Brief {
        text: format!(
            "{} Gate dry run: you are its developer. Intake: {}.\nYour part comes in the plan.\nAnswer in a line once you \
             have started, or say what blocks it.",
            desk.task,
            folder.join("intake.md").display()
        ),
        kind: Kind::Ask(AnsweredBy::Words),
    };
    assert_eq!(co.brief(desk.id(), "local_peer", None)?, words);
    fs::write(desk.path("plan.md"), OWNED)?;
    let brief = co.brief(desk.id(), "local_developer", None)?;
    let rows = format!(
        "\nYour rows of {}:\n| A. `next_owners` | dry-developer | `build/co/task.py` |\n",
        folder.join("plan.md").display()
    );
    assert!(brief.text.contains(&rows), "{}", brief.text);
    let takes = |rows: &[&str]| {
        let row = |row: &&str| {
            AskedAct::Take(Subtask {
                task: desk.id().clone(),
                row: (*row).to_owned(),
            })
        };
        Kind::Ask(AnsweredBy::Acts(rows.iter().map(row).collect()))
    };
    assert_eq!(brief.kind, takes(&["A"]));
    assert_eq!(co.brief(desk.id(), "local_peer", None)?, words);

    let took = "dry-developer (took; was free (developer))";
    let plan = |a: &str, state: &str, c: &str| {
        format!(
            "| row | owner | after | state |\n|---|---|---|---|\n| A | {a} | – | {state} |\n\
             | B | dry-developer | A | open |\n| C | {c} | – | open |\n"
        )
    };
    for (plan, kind) in [
        (plan("dry-peer", "open", "dry-developer"), takes(&["C"])),
        (
            plan("dry-peer", "done", "dry-developer"),
            takes(&["B", "C"]),
        ),
        (plan("dry-peer", "open", took), Kind::Notice),
    ] {
        fs::write(desk.path("plan.md"), &plan)?;
        let brief = co.brief(desk.id(), "local_developer", None)?;
        assert_eq!(brief.kind, kind, "{plan}");
        assert!(!brief.text.contains("Answer in a line"), "{}", brief.text);
    }
    Ok(())
}

/// A free row naming no repo of a multi repo task is offered like any other, and its writer is told once to name the
/// ones it changes. Breaks: drop the line, and nobody says that its taker works in every repo; compare no row before,
/// and each later write says it again.
#[test]
fn a_free_row_naming_no_repo_of_a_multi_repo_task_is_told_to_its_writer_and_offered()
-> Outcome {
    let desk = Desk::open()?.with_second_repo()?;
    desk.hire("dev-9", "developer", "claude")?;
    let task = desk.store().load(&desk.task)?;
    let roster = Roster::of(desk.store())?;
    let row = "| C. ring | free (developer) | `build/co/cli.py` |";
    let written = format!("{OWNED}{row}\n");
    let one = task.free(row, &roster, &StaffLimits::default())?;
    let takers = one.takers.as_ref().map_err(ToString::to_string)?;
    assert!(
        takers.iter().any(|member| member.name == "dev-9"),
        "{takers:?}"
    );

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

/// Breaks: take a repository of the task for a foreign one; compare no row before, and each later write says it again;
/// name a task that is not the only one with it.
#[test]
fn a_row_that_names_a_repo_of_another_task_is_told_once() -> Outcome {
    let desk = Desk::open()?;
    let other = desk.open_task("Bus times")?;
    let more = ReposAdded {
        repos: vec![SECOND_REPO.to_owned()],
    };
    desk.write_to(&other, "manager", more.clone())?;
    let task = desk.store().load(&desk.task)?;
    let said = |before: &str, after: &str| -> Outcome<Vec<String>> {
        Ok(planned(before, after).astray(&task, &desk.store().tasks()?.tasks))
    };
    let told = |holder: &str| {
        format!(
            "C names {SECOND_REPO}, which {0} does not have{holder}. Where the row changes it, the manager adds it: `co \
             task repos {0} add {SECOND_REPO}`",
            task.id
        )
    };
    let alone = told(&format!("; {other} has it"));
    let row = |files: &str| format!("{OWNED}| C. ring | free (developer) | {files} |\n");
    let named = row(&format!("`src` of {SECOND_REPO}"));
    let linked = row(&format!("https://github.com/{SECOND_REPO}/pull/7"));
    for written in [&named, &linked] {
        assert_eq!(said(OWNED, written)?, slice::from_ref(&alone));
    }
    assert_eq!(said(&named, &linked)?, Vec::<String>::new(), "it was told");
    let own = row(&format!("`src` of {}", task.repos[0]));
    assert_eq!(said(OWNED, &own)?, Vec::<String>::new());

    let third = desk.open_task("Recipe book")?;
    desk.write_to(&third, "manager", more)?;
    assert_eq!(said(OWNED, &named)?, [told("")], "two tasks have it");
    Ok(())
}

/// A freed row is offered only to members co take accepts. Break: drop `take_refusal`, and an architect and a member of
/// another harness are offered a developer's row.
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
    let one = task.free(row, &roster, &StaffLimits::default())?;
    let takers: Vec<&str> = one
        .takers
        .iter()
        .flatten()
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(takers, ["dev-a", "dev-b"]);
    Ok(())
}

/// Breaks: ask of a row that was done before the write, and an edit asks again; read the bare word alone, and the owner
/// of a row done with a note hears nothing.
#[test]
fn a_row_closed_as_done_asks_its_owner_once() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-a", "developer", "claude")?;
    desk.hire("arch-a", "architect", "claude")?;
    let roster = Roster::of(desk.store())?;
    let head = "| Part | Owner | State |\n|---|---|---|\n";
    let plan = |a: &str, b: &str| {
        format!("{head}| A. lock | dev-a | {a} |\n| B. shape | arch-a | {b} |\n")
    };
    let ended = |before: &str, after: &str| planned(before, after).ended(&roster);
    let texts = |before: &str, after: &str| {
        ended(before, after)
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    };
    let asked = |row: &str| {
        format!(
            "row {row} done. Did you learn what the next one needs? `co memory propose`; nothing is a good answer. Clean \
             up: remove its worktrees, `cargo clean` each clone and each `--target-dir`."
        )
    };
    let open = plan("open", "open");
    assert_eq!(
        texts(&open, &plan("done", "done")),
        [asked("A"), asked("B")]
    );
    assert_eq!(
        texts(&open, &plan("done (merged)", "open")),
        [asked("A")],
        "with a note"
    );
    assert_eq!(
        ended(&plan("done (merged)", "open"), &plan("done", "open")),
        [],
        "the note goes, and it was done before"
    );
    for state in ["done", "dropped", "open, PR up"] {
        let (before, after) = (
            plan("done", "open"),
            plan("done", state).replace("lock", "the lock"),
        );
        assert_eq!(
            ended(&before, &after).len(),
            usize::from(state == "done"),
            "{state}"
        );
    }
    let shared = format!(
        "{}| A. a later lock | dev-a | open |\n",
        plan("done", "open")
    );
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
    assert_eq!(
        said(head, &both.replace("open", "done")),
        Vec::<String>::new()
    );
    Ok(())
}

/// A freed row of a repository a member never works on is offered to the others of its role, the member named with its
/// limit, and a take of it is refused with the same words.
///
/// Break: leave the limits out of `take_refusal`, and the row is offered to the limited member.
#[test]
fn a_freed_row_passes_over_a_member_whose_limits_keep_it_from_the_repository() -> Outcome
{
    let desk = Desk::open()?;
    desk.hire("dev-a", "developer", "claude")?;
    desk.hire("dev-b", "developer", "claude")?;
    let task = desk.store().load(&desk.task)?;
    let roster = Roster::of(desk.store())?;
    let limits = StaffLimits {
        limits: vec![Limit {
            member: member_name("dev-b"),
            never: Never::Repos(vec![task.repos[0].clone()]),
            reason: "a test".into(),
        }],
        ..StaffLimits::default()
    };
    let line = "| C. ring | free (developer) | `build/co/cli.py` |";
    let one = task.free(line, &roster, &limits)?;
    let takers: Vec<&str> = one
        .takers
        .iter()
        .flatten()
        .map(|m| m.name.as_str())
        .collect();
    let words = format!("dev-b takes nothing on {} (a test)", task.repos[0]);
    assert_eq!(takers, ["dev-a"]);
    assert_eq!(
        one.passed_over
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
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
        staff: None,
    };
    let refused = task.take_refusal(&taker, &one.row).ok_or("a refusal")?;
    assert!(refused.to_string().contains(&words), "{refused}");
    Ok(())
}

/// A row whose whole work is a review goes to nobody who takes no reviews, and names them as passed over; any other row does.
///
/// Break: ask the limits about the row's repositories alone, or take each row that links a request for its review.
#[test]
fn a_row_that_is_a_review_passes_over_who_takes_no_reviews() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-a", "developer", "claude")?;
    desk.hire("dev-b", "developer", "claude")?;
    let task = desk.store().load(&desk.task)?;
    let roster = Roster::of(desk.store())?;
    let limits = StaffLimits {
        limits: vec![Limit {
            member: member_name("dev-b"),
            never: Never::Reviews,
            reason: "a test".into(),
        }],
        ..StaffLimits::default()
    };
    for (files, takers, over) in [
        (
            "review https://github.com/ada/company/pull/9",
            vec!["dev-a"],
            vec!["dev-b takes no reviews (a test)"],
        ),
        ("`docs/review.md`", vec!["dev-a", "dev-b"], Vec::new()),
    ] {
        let line = format!(
            "| C. ring, https://github.com/ada/company/pull/9 | free (developer) | {files} |"
        );
        let one = task.free(&line, &roster, &limits)?;
        let names = one.takers.iter().flatten().map(|m| m.name.as_str());
        assert_eq!(names.collect::<Vec<_>>(), takers, "{files}");
        let passed = one.passed_over.iter().map(ToString::to_string);
        assert_eq!(passed.collect::<Vec<_>>(), over, "{files}");
    }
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
        ..StaffLimits::default()
    };
    let line = "| C. ring | free (developer) | `build/co/cli.py` |";
    let one = task.free(line, &roster, &limits)?;
    let takers: Vec<&str> = one
        .takers
        .iter()
        .flatten()
        .map(|m| m.name.as_str())
        .collect();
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
                staff: None,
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
