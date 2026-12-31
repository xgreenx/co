//! `co take`: a standing member takes an open plan row marked free for its role, and holds that role on the
//! task in the repos the row works in.

use std::fs;

use co_core::{
    Assigned,
    Body,
    Event,
    Paused,
    Refusal,
    Resumed,
    StaffLimits,
    StepTaken,
    TakeSaid,
    Taken,
};
use co_fixtures::{
    account,
    assert_alike,
    name,
    tasks::{
        REPO,
        repositories,
    },
};
use co_review::{
    company::Took,
    plan::{
        Freed,
        HandFile,
    },
    pr_row::JoinInto,
};
use co_store::{
    Plan,
    roster::Roster,
    store::{
        StoreError,
        TaskFile,
    },
    task::{
        Step,
        Tasks,
    },
};
use co_sys::Used;

use crate::fixture::{
    Desk,
    Outcome,
    Refused,
    SECOND_REPO,
    also,
    member,
};

/// Take's plan: rows free for each role, in either repo, one in none, one closed.
const PLAN: &str = concat!(
    "| row | owner | files | state |\n|---|---|---|---|\n\
| A. the gate | free (developer) | infra: secrets.tf | open |\n\
| B. the docs | free (developer) | ",
    name!(),
    ": docs/flow.md | open |\n\
| C. the release | free (release-operator) | ",
    name!(),
    ": runs.toml | open |\n\
| D. the board | free (developer) | ",
    name!(),
    ": build/co/board.py | done |\n\
| F. the notes | free (developer) | notes.md | open |\n\
| G. the review | free (reviewer) | ",
    name!(),
    ": build/co/plan.py | open |\n\
| H. the owners | free (code-owner) | ",
    name!(),
    ": CODEOWNERS; infra: CODEOWNERS | open |\n\
| I. the index | free (code-owner) | infra: index.md | open |\n\
| J. the readme | free (code-owner) | ",
    name!(),
    ": README.md | open |\n"
);

/// Take's `setUp`: the staffed task on two repos, `PLAN` written, and dev-9 a standing developer.
fn desk() -> Outcome<Desk> {
    let desk = Desk::open()?.with_second_repo()?;
    fs::write(desk.path("plan.md"), PLAN)?;
    desk.hire("dev-9", "developer", "claude")?;
    Ok(desk)
}

/// A row stays where its taker works, whatever its files cell says later. Break: read the files cell of a taken row.
#[test]
fn an_edit_of_the_files_cell_moves_no_taken_row() -> Outcome {
    let desk = desk()?;
    desk.co("dev-9").take(desk.id(), "A")?;
    let edited = desk.file("plan.md").replace(
        "| infra: secrets.tf |",
        concat!("| ", name!(), ": secrets.tf |"),
    );
    fs::write(desk.path("plan.md"), edited)?;
    let joins = |repo: &str| -> Outcome<Vec<String>> {
        let into = format!("https://github.com/{repo}/pull/9").parse()?;
        let joined =
            desk.co("dev-9")
                .rows_to_join(&into, &[], JoinInto::Open { at: None })?;
        Ok(joined.map_or_else(Vec::new, |joined| joined.rows))
    };
    assert_eq!(joins(SECOND_REPO)?, ["A"]);
    assert_eq!(joins(REPO)?, [] as [&str; 0]);
    Ok(())
}

/// Breaks: give a row whose state cell is of no known form; or refuse it without the forms.
#[test]
fn a_row_of_an_unknown_state_is_given_to_nobody_and_its_forms_are_named() -> Outcome {
    let desk = desk()?;
    let parked = desk
        .file("plan.md")
        .replace("secrets.tf | open", "secrets.tf | parked");
    fs::write(desk.path("plan.md"), parked)?;
    let why = desk.co("dev-9").take(desk.id(), "A").refused();
    let forms =
        "the state `parked` is none of `open`, `held (<why>)`, `done` and `dropped`";
    assert!(why.contains(forms), "{why}");
    Ok(())
}

/// A free row names its taker who holds its role in the repos it names. Breaks: drop the `Taken` append, and the
/// taker holds no role; drop the cell rewrite, and the row stays free for a second taker.
#[test]
fn a_free_row_names_its_taker_who_holds_its_role_in_the_repos_it_names() -> Outcome {
    let desk = desk()?;
    let before = Used::so_far().looks;
    let Took { task, row, .. } = desk.co("dev-9").take(desk.id(), "A")?;
    assert_eq!(Used::so_far().looks - before, 1);
    assert_eq!(row.id(), "A");
    assert!(desk.file("plan.md").contains(
        "| A. the gate | dev-9 (took; was free (developer)) | infra: secrets.tf | open |"
    ));
    let taker = member("dev-9");
    assert_eq!(task.role_of(&taker), Some("developer"));
    assert_eq!(
        task.names.get("local_dev-9").map(String::as_str),
        Some("dev-9")
    );
    assert_eq!(task.repos_of(&taker), repositories(&[SECOND_REPO]));
    let taken = Body::from(Taken {
        role: "developer".into(),
        member: "local_dev-9".into(),
        name: "dev-9".into(),
        row: "A".into(),
        repos: vec![SECOND_REPO.into()],
        word: None,
        leaves: None,
        said: TakeSaid::default(),
    });
    assert_alike!(task.events.last().map(|e| &e.body), Some(&taken));
    desk.hire("dev-8", "developer", "claude")?;
    let before = Used::so_far().looks;
    let again = desk.co("dev-8").take(desk.id(), "A").refused();
    assert_eq!(Used::so_far().looks - before, 1);
    assert!(
        again.starts_with(&format!(
            "row A of {} is not free for a developer: its owner cell reads 'dev-9",
            desk.task
        )),
        "{again}"
    );
    Ok(())
}

/// A row naming no repo of a multi repo task gives its taker every repo of the task. Break: scope it to the repos its
/// files cell names, and the taker works in none.
#[test]
fn a_row_naming_no_repo_of_a_multi_repo_task_gives_its_taker_all_of_them() -> Outcome {
    let desk = desk()?;
    let Took { task, .. } = desk.co("dev-9").take(desk.id(), "F")?;
    assert_eq!(
        task.repos_of(&member("dev-9")),
        repositories(&[REPO, SECOND_REPO])
    );
    assert!(desk.file("plan.md").contains(
        "| F. the notes | dev-9 (took; was free (developer)) | notes.md | open |"
    ));
    Ok(())
}

/// A one-repo task scopes any row to its repo, and a further take records its row's repos.
#[test]
fn a_single_repo_task_scopes_any_row_to_its_one_repo() -> Outcome {
    let desk = desk()?;
    let single = desk.open_task("One repo")?;
    fs::write(
        desk.store().root().join(&single).join("plan.md"),
        format!("{PLAN}| L. the log | free (developer) | log.md | open |\n"),
    )?;
    let Took { task, .. } = desk.co("dev-9").take(&single.parse()?, "F")?;
    assert_eq!(task.repos_of(&member("dev-9")), repositories(&[REPO]));
    let Took { task, .. } = desk.co("dev-9").take(&single.parse()?, also("L"))?;
    let rows = task.events.iter().filter_map(|e| match &e.body {
        Body::Taken(taken) => Some((taken.row.as_str(), taken.repos.clone())),
        _ => None,
    });
    assert_eq!(
        rows.collect::<Vec<_>>(),
        [("F", vec![REPO.to_owned()]), ("L", vec![REPO.to_owned()])]
    );
    Ok(())
}

/// Names: a take of a row someone took lists the rows a take gives the caller, as the commands that take them, and
/// says so when none is left: rows of other roles and closed rows are left out.
/// Break: the refusal alone.
#[test]
fn a_take_of_a_taken_row_lists_the_rows_free_for_the_caller() -> Outcome {
    let desk = desk()?;
    desk.co("dev-9").take(desk.id(), "A")?;
    desk.hire("dev-8", "developer", "claude")?;
    let task = &desk.task;
    let taken = format!(
        "row A of {task} is not free for a developer: its owner cell reads 'dev-9 (took; was free (developer))'."
    );

    let refused = desk.co("dev-8").take(&task.parse()?, "A").refused();
    assert_eq!(
        refused,
        format!(
            "{taken}\nFree for a developer in {task}:\n- co take {task} B: B. the docs\n- co take {task} F: F. the notes"
        )
    );

    for row in ["B", "F"] {
        desk.co("dev-9").take(&task.parse()?, also(row))?;
    }
    let refused = desk.co("dev-8").take(&task.parse()?, "A").refused();
    assert_eq!(
        refused,
        format!("{taken}\nNo row of {task} is free for a developer.")
    );
    Ok(())
}

/// A reviewer takes a reviewer row as the developer, and no developer row.
#[test]
fn a_reviewer_takes_a_reviewer_row_as_the_developer_and_no_developer_row() -> Outcome {
    let desk = desk()?;
    desk.hire("rev-9", "reviewer", "claude")?;
    let reviewer = member("rev-9");
    let Took { task, .. } = desk.co("rev-9").take(desk.id(), "G")?;
    assert_eq!(
        (task.role_of(&reviewer), task.repos_of(&reviewer)),
        (Some("developer"), repositories(&[REPO]))
    );
    let refused = desk.co("dev-9").take(desk.id(), "G").refused();
    assert!(
        refused.starts_with(&format!(
            "row G of {} is not free for a developer",
            desk.task
        )),
        "{refused}"
    );
    let refused = desk.co("rev-9").take(desk.id(), "A").refused();
    assert!(
        refused.starts_with(&format!(
            "row A of {} is not free for a reviewer (reviewers take no developer rows)",
            desk.task
        )),
        "{refused}"
    );
    Ok(())
}

/// A code owner takes a row of one repo only. Breaks: drop the check, and it owns two with row H; check the row
/// alone, and row J widens it to two.
#[test]
fn a_code_owner_takes_a_row_of_one_repo_only() -> Outcome {
    let desk = desk()?;
    desk.hire("own-9", "code-owner", "claude")?;
    let owner = member("own-9");
    assert_eq!(
        desk.co("own-9").take(desk.id(), "H").refused(),
        format!(
            "a code owner owns one repo; with row H of {task}, own-9 works in {REPO}, {SECOND_REPO}.\nFree for a \
             code-owner in {task}:\n- co take {task} I: I. the index\n- co take {task} J: J. the readme",
            task = desk.task
        )
    );
    assert_eq!(desk.file("plan.md"), PLAN, "nothing written");
    let Took { task, .. } = desk.co("own-9").take(desk.id(), "I")?;
    assert_eq!(
        (task.role_of(&owner), task.repos_of(&owner)),
        (Some("code-owner"), repositories(&[SECOND_REPO]))
    );
    let taken = desk.file("plan.md");
    assert_eq!(
        desk.co("own-9").take(desk.id(), "J").refused(),
        format!(
            "a code owner owns one repo; with row J of {task}, own-9 works in {SECOND_REPO}, {REPO}.\nNo row of \
             {task} is free for a code-owner.",
            task = desk.task
        )
    );
    assert_eq!(desk.file("plan.md"), taken);
    assert_eq!(
        desk.store().load(&desk.task)?.repos_of(&owner),
        repositories(&[SECOND_REPO])
    );
    Ok(())
}

/// A bound peer records no push self-review, so a row it took could
/// never be pushed.
#[test]
fn a_peer_bound_to_review_an_author_takes_no_row() -> Outcome {
    let desk = desk()?;
    desk.hire("peer", "developer", "claude")?;
    assert_eq!(
        desk.co("peer").take(desk.id(), "A").refused(),
        format!(
            "dry-peer reviews dry-developer's PRs in {}, and a reviewer of an author records no self-review of its \
             own: ask the manager to assign it without --reviews first.",
            desk.task
        )
    );
    assert_eq!(desk.file("plan.md"), PLAN, "nothing written");
    Ok(())
}

/// The cell carries the name the task knows its taker by.
#[test]
fn a_member_known_by_another_name_takes_under_that_name() -> Outcome {
    let desk = desk()?;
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
    let Took { task, .. } = desk.co("dev-9").take(desk.id(), "A")?;
    assert!(
        desk.file("plan.md")
            .contains("| A. the gate | bob-dev (took; was free (developer)) | infra: secrets.tf | open |")
    );
    assert_eq!(
        task.names.get("local_dev-9").map(String::as_str),
        Some("bob-dev")
    );
    Ok(())
}

/// A further row of the same role adds its repos, and a member assigned with every repo keeps them when it takes a
/// row.
#[test]
fn a_further_row_adds_its_repos_and_a_member_with_every_repo_keeps_them() -> Outcome {
    let desk = desk()?;
    let taker = member("dev-9");
    let Took { task, .. } = desk.co("dev-9").take(desk.id(), "A")?;
    assert_eq!(task.repos_of(&taker), repositories(&[SECOND_REPO]));
    let Took { task, .. } = desk.co("dev-9").take(desk.id(), also("B"))?;
    assert_eq!(task.repos_of(&taker), repositories(&[REPO, SECOND_REPO]));
    let desk = self::desk()?;
    desk.hire("developer", "developer", "claude")?;
    let Took { task, .. } = desk.co("developer").take(desk.id(), "A")?;
    assert_eq!(
        task.repos_of(&member("developer")),
        repositories(&[REPO, SECOND_REPO])
    );
    assert!(
        desk.file("plan.md")
            .contains("| A. the gate | dry-developer (took; was free (developer))")
    );
    Ok(())
}

/// A session off the staff, in another harness or role, or for a closed task, is refused; the role refusal names
/// the member by its roster name. Breaks: drop each check, and its case takes the row.
#[test]
fn a_session_off_the_staff_in_another_harness_another_role_or_a_closed_task_is_refused()
-> Outcome {
    let desk = desk()?;
    desk.hire("moss-9", "developer", "antigravity")?;
    desk.hire("architect", "developer", "claude")?;
    let task = desk.task.clone();
    let off = |session: &str| {
        format!(
            "session {session} is no standing member, and only a standing member takes a row."
        )
    };
    let not_free = |row: &str, cell: &str| {
        format!(
            "row {row} of {task} is not free for a developer: its owner cell reads '{cell}'.\nFree for a developer in \
             {task}:\n- co take {task} A: A. the gate\n- co take {task} B: B. the docs\n- co take {task} F: F. the notes"
        )
    };
    for (key, row, refusal) in [
        ("stranger", "A", off("local_stranger")),
        (
            "moss-9",
            "A",
            "moss-9 works in antigravity, not in Claude Code, and takes only a row whose owner cell names it: `only \
             moss-9`."
                .to_owned(),
        ),
        ("dev-9", "C", not_free("C", "free (release-operator)")),
        ("dev-9", "D", not_free("D", "free (developer)")),
        ("dev-9", "Z", format!("{task}'s plan.md has 0 rows named 'Z', not one.")),
        (
            "architect",
            "A",
            format!("architect is architect in {task}; one role per session per task."),
        ),
    ] {
        assert_eq!(desk.co(key).take(&task.parse()?, row).refused(), refusal);
    }
    assert_eq!(desk.file("plan.md"), PLAN, "nothing written");
    assert!(
        !desk
            .store()
            .load(&task)?
            .members
            .contains_key("local_dev-9")
    );
    desk.write_as(
        "manager",
        StepTaken {
            step: Step::Done.name().into(),
            note: "stopped: the owner stopped the pilot".into(),
        },
    )?;
    assert_eq!(
        desk.co("dev-9").take(&task.parse()?, "A").refused(),
        format!("{task} is closed.")
    );
    Ok(())
}

/// Breaks: refuse a member of another harness the row that names it alone; or join a small free row to that.
#[test]
fn a_member_of_another_harness_takes_the_row_that_names_it_alone() -> Outcome {
    let desk = desk()?;
    desk.hire("moss-9", "developer", "antigravity")?;
    let plan = PLAN.replace(
        "| A. the gate | free (developer) |",
        "| A. the gate | only moss-9 |",
    );
    fs::write(desk.path("plan.md"), &plan)?;
    desk.co("moss-9").take(desk.id(), "A")?;
    assert_eq!(
        desk.file("plan.md"),
        plan.replace("| only moss-9 |", "| moss-9 (took; was only moss-9) |")
    );
    Ok(())
}

/// The take writes its cell under the store lock, so a lead's stale
/// body cannot revert it.
#[test]
fn a_plan_body_built_before_a_take_is_refused() -> Outcome {
    let desk = desk()?;
    let base = desk.held("plan.md")?;
    desk.co("dev-9").take(desk.id(), "A")?;
    let stale = base.replace("the docs", "the flow docs");
    let refused = desk
        .co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, &stale, Some(&base)))
        .refused();
    assert!(
        refused.contains("moved since the text your body was built from"),
        "{refused}"
    );
    assert!(
        desk.file("plan.md")
            .contains("dev-9 (took; was free (developer))")
    );
    Ok(())
}

/// Break: let another member take the row, let one of several owners take it, or give a row that waits.
#[test]
fn a_row_that_names_one_member_is_taken_by_that_member_alone() -> Outcome {
    let desk = Desk::open()?;
    for name in ["dev-8", "dev-9"] {
        desk.hire(name, "developer", "claude")?;
    }
    let table = "| row | owner | after | state |\n|---|---|---|---|\n| A. one | dev-9 (from dev-8) | | open |\n\
                 | B. two | only dev-9 | | open |\n| C. three | dev-8, dev-9 | | open |\n\
                 | D. four | dev-9 | C | open |\n";
    fs::write(desk.path("plan.md"), table)?;
    for (key, row, owner) in [
        ("dev-8", "A", "dev-9 (from dev-8)"),
        ("dev-8", "B", "only dev-9"),
        ("dev-9", "C", "dev-8, dev-9"),
    ] {
        let refused = desk.co(key).take(desk.id(), row).refused();
        let cell = format!("its owner cell reads '{owner}'.");
        assert!(refused.contains(&cell), "{refused}");
    }
    let waits = desk.co("dev-9").take(desk.id(), "D").refused();
    assert_eq!(waits, format!("row D of {} waits for `C`.", desk.task));
    for (row, cell) in [
        ("A", "| dev-9 (took; was dev-9 (from dev-8)) |"),
        ("B", "| dev-9 (took; was only dev-9) |"),
    ] {
        let Took { task, .. } = desk.co("dev-9").take(desk.id(), also(row))?;
        assert_eq!(task.role_of(&member("dev-9")), Some("developer"));
        assert!(
            desk.file("plan.md").contains(cell),
            "{}",
            desk.file("plan.md")
        );
    }
    Ok(())
}

/// Breaks: give a named row to a member of another role, or one that `only` holds or its member took; or take a name that
/// nobody has for one of the taker's role.
#[test]
fn a_named_row_nobody_began_is_taken_by_another_of_its_role_where_the_settings_open_it()
-> Outcome {
    let desk = Desk::open()?;
    for (name, role) in [
        ("dev-8", "developer"),
        ("dev-9", "developer"),
        ("arch-9", "architect"),
    ] {
        desk.hire(name, role, "claude")?;
    }
    let table = "| row | owner | state |\n|---|---|---|\n| A. one | dev-9 | open |\n| B. two | only dev-9 | open |\n\
                 | C. three | dev-9 (took; was dev-9) | open |\n| D. four | dev-7 | open |\n\
                 | E. five | arch-9 | open |\n";
    fs::write(desk.path("plan.md"), table)?;
    let closed = desk.co("dev-8").take(desk.id(), "A").refused();
    assert!(closed.contains("its owner cell reads 'dev-9'."), "{closed}");
    let desk = desk.sharing();
    for (row, why) in [
        ("B", "its owner cell reads 'only dev-9'."),
        ("C", "its owner cell reads 'dev-9 (took; was dev-9)'."),
        (
            "D",
            "reads 'dev-7'. No member has that name, so a team lead writes a role there.",
        ),
        ("E", "its owner cell reads 'arch-9'."),
    ] {
        let refused = desk.co("dev-8").take(desk.id(), row).refused();
        assert!(refused.contains(why), "{refused}");
    }
    let Took { row, .. } = desk.co("dev-8").take(desk.id(), "A")?;
    assert_eq!(
        (row.taker(), row.taken_from()),
        (Some("dev-8"), Some("dev-9"))
    );
    Ok(())
}

/// A take names a row
/// by its plain id, whatever marks the label or the argument carries.
#[test]
fn a_bold_or_italic_label_names_the_row_by_its_plain_id() -> Outcome {
    let desk = Desk::open()?;
    let table = "| row | owner |\n|---|---|\n| **F12. Fees** | free (developer) |\n| _F13_: x | dev-4 |\n| **F14** | dev-4 |\n";
    fs::write(desk.path("plan.md"), table)?;
    desk.hire("dev-bold", "developer", "claude")?;
    assert_eq!(
        desk.co("dev-bold").take(desk.id(), "_F13_:").refused(),
        format!(
            "row F13 of {task} is not free for a developer: its owner cell reads 'dev-4'.\nFree for a developer in \
             {task}:\n- co take {task} F12: **F12. Fees**",
            task = desk.task
        )
    );
    let Took { task, row, .. } = desk.co("dev-bold").take(desk.id(), "**F12.")?;
    assert_eq!(
        (row.id(), task.role_of(&member("dev-bold"))),
        ("F12", Some("developer"))
    );
    Ok(())
}

/// Rows that share their first word, two of them open, one done.
const SHARED: &str = concat!(
    "| row | owner | files | state |\n|---|---|---|---|\n\
| **alert: the fee page** | free (developer) | ",
    name!(),
    ": fee.md | open |\n\
| **alert: the fee route** | free (developer) | ",
    name!(),
    ": route.md | open |\n\
| **alert: the old page** | free (developer) | ",
    name!(),
    ": old.md | done |\n\
| **Report 1: a greeting** | free (developer) | ",
    name!(),
    ": one.md | open |\n\
| **Report 2: none** | dev-4 | ",
    name!(),
    ": two.md | done |\n"
);

/// A take names a row whose first word other rows share by more of its label's words, and writes that row's owner cell
/// alone. Break: match on the first word only, and the take refuses as two rows named 'alert'.
#[test]
fn a_shared_first_word_takes_the_row_its_label_s_words_name() -> Outcome {
    let desk = Desk::open()?;
    fs::write(desk.path("plan.md"), SHARED)?;
    desk.hire("dev-9", "developer", "claude")?;
    let Took { row, .. } = desk.co("dev-9").take(desk.id(), "alert: the fee route")?;
    assert_eq!(row.label, "**alert: the fee route**");
    assert_eq!(
        desk.file("plan.md"),
        SHARED.replace(
            "| **alert: the fee route** | free (developer) |",
            "| **alert: the fee route** | dev-9 (took; was free (developer)) |"
        )
    );
    Ok(())
}

/// One shared word names no one open row: the refusal lists the open rows it names, and nothing is written. Break: list
/// every row the word names, and the done row shows too.
#[test]
fn a_shared_first_word_alone_refuses_and_lists_the_open_rows_it_names() -> Outcome {
    let desk = Desk::open()?;
    fs::write(desk.path("plan.md"), SHARED)?;
    desk.hire("dev-9", "developer", "claude")?;
    assert_eq!(
        desk.co("dev-9").take(desk.id(), "alert").refused(),
        format!(
            "{}'s plan.md has 2 rows named 'alert': name one by more words of its label.\n\
             - **alert: the fee page**\n- **alert: the fee route**",
            desk.task
        )
    );
    assert_eq!(desk.file("plan.md"), SHARED);
    Ok(())
}

/// A first word one open row and a closed one share names the open row. Break: count closed rows too, and the take
/// refuses as two rows named 'Report'.
#[test]
fn a_first_word_a_closed_row_shares_takes_the_open_one() -> Outcome {
    let desk = Desk::open()?;
    fs::write(desk.path("plan.md"), SHARED)?;
    desk.hire("dev-9", "developer", "claude")?;
    let Took { row, .. } = desk.co("dev-9").take(desk.id(), "Report")?;
    assert_eq!(row.label, "**Report 1: a greeting**");
    Ok(())
}

/// A header and rows A and B, which `co plan` writes before each committed take.
const COMMITTED: &str = concat!(
    "| task | owner | files it owns | state |\n|---|---|---|---|\n\
| A. ci | free (developer) | parser: ci | open |\n\
| B. docs | dry-developer | ",
    account!(),
    "/",
    name!(),
    ": docs | open |\n"
);

/// The task on its branch, `COMMITTED` written by the manager's `co plan`,
/// and dev-9 a standing developer.
fn committed() -> Outcome<Desk> {
    let desk = Desk::committed()?;
    desk.co("manager")
        .plan(&desk.rewrite(HandFile::Plan, COMMITTED, None))?;
    desk.hire("dev-9", "developer", "claude")?;
    Ok(desk)
}

/// The push gate's author reads `planned`, so a take
/// writes plan.md as `co plan` does. Break: write it under another kind, and the plan keeps the free cell.
#[test]
fn a_take_counts_as_the_plan_co_last_wrote() -> Outcome {
    let desk = committed()?;
    desk.co("dev-9").take(desk.id(), "A")?;
    assert!(
        desk.planned()?
            .contains("| A. ci | dev-9 (took; was free (developer)) |")
    );
    Ok(())
}

/// Break: write nothing where the file reads as `co plan` was handed it, and a hand edit that the lead takes over stays
/// one. Or say nothing of the rows that it left, in what the lead reads.
#[test]
fn co_plan_takes_over_the_text_that_a_hand_edit_left() -> Outcome {
    let desk = committed()?;
    let edited = format!(
        "{}| X. more | free (developer) | {REPO}: x | open |\n",
        desk.file("plan.md")
    );
    fs::write(desk.path("plan.md"), &edited)?;
    let why = desk.co("dev-9").take(desk.id(), "X").refused();
    assert!(why.starts_with("rows X of"), "{why}");
    let written = desk.planned()?;
    let planned =
        desk.co("manager")
            .plan(&desk.rewrite(HandFile::Plan, &edited, None))?;
    assert_eq!(
        (&planned.before, &planned.after),
        (&written, &edited),
        "its owners are told what is new since `co plan`"
    );
    let told = planned.takes_over().ok_or("it says nothing")?;
    assert!(told.contains("past `co plan`: rows X. All"), "{told}");
    assert_eq!(desk.planned()?, edited);
    let again = desk
        .co("manager")
        .plan(&desk.rewrite(HandFile::Plan, &edited, None))?;
    assert_eq!(again.takes_over(), None);
    desk.co("dev-9").take(desk.id(), "X")?;
    Ok(())
}

/// Break: compare the text that `co plan` is handed with the file, which holds the edit already: a row that was typed done by hand
/// counts as ended by `co`, and one that was opened again by hand is open with no word of it in the log.
#[test]
fn an_edit_that_co_plan_takes_over_passes_the_checks_of_a_write() -> Outcome {
    let desk = committed()?;
    let written = desk.file("plan.md");
    let typed = written.replace("docs | open |", "docs | done |");
    assert_ne!(typed, written);
    fs::write(desk.path("plan.md"), &typed)?;
    let rewrite = desk.rewrite(HandFile::Plan, &typed, None);
    let why = desk.co("manager").plan(&rewrite).refused();
    assert!(why.contains("cannot stand as written"), "{why}");
    assert_eq!(desk.planned()?, written);

    // A write that puts the row back takes nothing over.
    let rewrite = desk.rewrite(HandFile::Plan, &written, None);
    assert_eq!(desk.co("manager").plan(&rewrite)?.takes_over(), None);
    desk.store().write(|write| {
        let ends = |_: &str| Ok::<_, StoreError>(typed.clone());
        write.replace(&desk.task, TaskFile::Plan, ends, "plan.md")
    })?;
    let opened = desk
        .file("plan.md")
        .replace("docs | done |", "docs | open |");
    fs::write(desk.path("plan.md"), &opened)?;
    desk.co("manager")
        .plan(&desk.rewrite(HandFile::Plan, &opened, None))?;
    let task = desk.store().load(&desk.task)?;
    let opens = |event: &&Event| matches!(&event.body, Body::RowOpened(_));
    assert_eq!(task.events.iter().filter(opens).count(), 1);
    Ok(())
}

/// `plan.md` is hand-editable, and a take commits the whole file as
/// co's plan, so a row written or changed by hand, the taken one or another, or a header edit, grants nothing. Break:
/// check only the taken row, and dev-9's hand edit of row B becomes the plan the push gate reads.
#[test]
fn a_take_reads_the_plan_as_co_plan_last_wrote_it() -> Outcome {
    let desk = committed()?;
    let planned = desk.file("plan.md");
    let row_b = concat!(
        "| B. docs | dry-developer | ",
        account!(),
        "/",
        name!(),
        ": docs | open |\n"
    );
    for (name, text, row, refused) in [
        (
            "a hand-added row",
            format!("{planned}| X. mine | free (developer) | {REPO}: x | open |\n"),
            "X",
            "rows X",
        ),
        (
            "a hand-changed cell",
            planned.replace("parser: ci", &format!("{REPO}: ci")),
            "A",
            "rows A",
        ),
        (
            "another row's owner",
            planned.replace("| B. docs | dry-developer |", "| B. docs | dev-9 |"),
            "A",
            "rows B",
        ),
        (
            "swapped header names",
            planned.replace("| files it owns | state |", "| state | files it owns |"),
            "A",
            "the text",
        ),
        (
            "a renamed state header",
            planned.replace("| files it owns | state |", "| files it owns | status |"),
            "A",
            "the text",
        ),
        ("a deleted row", planned.replace(row_b, ""), "A", "rows B"),
        (
            "a duplicated row",
            format!("{planned}{row_b}"),
            "A",
            "rows B",
        ),
        (
            "seven rows more, of which five are named",
            ["C", "D", "E", "F", "G", "H", "I"]
                .iter()
                .fold(planned.clone(), |plan, id| {
                    plan + &row_b.replace("| B. ", &format!("| {id}. "))
                }),
            "A",
            "rows C, D, E, F, G and 2 more",
        ),
    ] {
        fs::write(desk.path("plan.md"), &text)?;
        let said = desk.co("dev-9").take(desk.id(), row).refused();
        let (what, verb) = match refused {
            "the text" => (
                "the text",
                "reads otherwise than `co plan` last wrote it: ask the team lead to write it",
            ),
            _ => (
                refused,
                "read otherwise than `co plan` last wrote them: ask the team lead to write them",
            ),
        };
        assert_eq!(
            said,
            format!("{what} of {}'s plan.md {verb} with co plan.", desk.task),
            "{name}"
        );
        assert_eq!(
            desk.store().load(&desk.task)?.role_of(&member("dev-9")),
            None,
            "{name}"
        );
        assert!(!desk.planned()?.contains("dev-9"), "{name}");
    }
    Ok(())
}

/// In a paused task no row is given, whoever asks, and none is offered; once the owner lets it go on, the row is there
/// to take. Breaks: drop the pause from the member's refusals, and the row is taken; from the row's, and it is offered.
#[test]
fn a_paused_task_gives_and_offers_no_row() -> Outcome {
    let desk = desk()?;
    desk.write_as(
        "manager",
        Paused {
            word: "W-0001".parse()?,
        },
    )?;
    let refused = desk.co("dev-9").take(desk.id(), "A").refused();
    assert!(
        refused.contains("paused") && refused.contains("W-0001"),
        "{refused}"
    );
    assert_eq!(desk.file("plan.md"), PLAN, "nothing written");

    let task = desk.store().load(&desk.task)?;
    let (roster, limits) = (Roster::of(desk.store())?, StaffLimits::default());
    let rows = Plan::from(PLAN).open_rows().into_iter();
    let freed: Vec<Freed> = rows
        .filter_map(|row| Freed::of(row, &task, &roster, &limits))
        .collect();
    assert!(!freed.is_empty());
    for row in &freed {
        let why = row.takers.as_ref().map_err(Refusal::reason);
        assert!(why.is_err_and(|why| why.contains("W-0001")), "{row:?}");
    }

    desk.write_as(
        "manager",
        Resumed {
            word: "W-0002".parse()?,
        },
    )?;
    desk.co("dev-9").take(desk.id(), "A")?;
    Ok(())
}
