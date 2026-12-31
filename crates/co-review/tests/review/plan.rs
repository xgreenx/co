//! `co plan`: a task's own manager or team lead writes its hand files whole, and a body
//! built from text the file no longer holds is refused.

use std::{
    fs,
    os::unix::fs::symlink,
};

use co_core::{
    Paused,
    TakeSaid,
    TaskId,
};
use co_review::{
    plan::HandFile,
    wanted::Wanted,
};
use co_store::Next;

use crate::fixture::{
    Desk,
    Outcome,
    Refused,
};

/// A plan is written whole and its diff printed.
#[test]
fn a_plan_is_written_whole_and_its_diff_printed() -> Outcome {
    let desk = Desk::open()?;
    let base = desk.held("plan.md")?;
    desk.co("team-lead").plan(&desk.rewrite(
        HandFile::Plan,
        "# plan\n\n| a |\n| b |",
        Some(&base),
    ))?;
    assert_eq!(desk.file("plan.md"), "# plan\n\n| a |\n| b |\n");
    let base = desk.held("plan.md")?;
    let planned = desk.co("manager").plan(&desk.rewrite(
        HandFile::Plan,
        "# plan\n\n| a |\n| c |\n",
        Some(&base),
    ))?;
    assert_eq!(
        planned.diff(),
        "--- plan.md before\n+++ plan.md\n@@ -1,4 +1,4 @@\n # plan\n \n | a |\n-| b |\n+| c |\n"
    );
    let base = desk.held("plan.md")?;
    let same = desk.co("manager").plan(&desk.rewrite(
        HandFile::Plan,
        "# plan\n\n| a |\n| c |",
        Some(&base),
    ))?;
    assert_eq!(same.diff(), "");
    let keys = desk.co("team-lead").plan(&desk.rewrite(
        HandFile::ThreatModel,
        "Keys",
        Some(""),
    ))?;
    assert!(keys.diff().contains("\n+Keys"), "{}", keys.diff());
    let base = desk.held("discovery.md")?;
    let options = desk.co("team-lead").plan(&desk.rewrite(
        HandFile::Discovery,
        "Options",
        Some(&base),
    ))?;
    assert!(options.diff().contains("\n+Options"), "{}", options.diff());
    Ok(())
}

/// A file whose line ends change shows every changed line, so a write over a CRLF file never reads as "holds this
/// text". Break: diff the lines without their ends.
#[test]
fn a_write_that_changes_only_line_ends_shows_them() -> Outcome {
    let desk = Desk::open()?;
    desk.co("manager").plan(&desk.rewrite(
        HandFile::Plan,
        "# plan\r\n\r\n| A | x |\r\n",
        None,
    ))?;
    let planned = desk.co("manager").plan(&desk.rewrite(
        HandFile::Plan,
        "# plan\n\n| A | x |\n",
        None,
    ))?;
    assert_eq!(
        planned.diff(),
        "--- plan.md before\n+++ plan.md\n@@ -1,3 +1,3 @@\n-# plan\r\n-\r\n-| A | x |\r\n+# plan\n+\n+| A | x |\n"
    );
    Ok(())
}

/// `co task show` reads a CRLF file's CRs away, so the base
/// compares by its lines. Break: compare the raw texts.
#[test]
fn a_plan_file_with_crlf_line_ends_can_be_written_again() -> Outcome {
    let desk = Desk::open()?;
    let base = desk.held("plan.md")?;
    desk.co("manager").plan(&desk.rewrite(
        HandFile::Plan,
        "# plan\r\n\r\n| A | x |\r\n",
        Some(&base),
    ))?;
    let shown = desk.held("plan.md")?.replace("\r\n", "\n");
    desk.co("team-lead").plan(&desk.rewrite(
        HandFile::Plan,
        "# plan\n\n| A | y |",
        Some(&shown),
    ))?;
    assert_eq!(desk.file("plan.md"), "# plan\n\n| A | y |\n");
    Ok(())
}

/// Two writers read plan.md and the first writes; the
/// second's body would revert its row. Break: drop the base check, and the second write reverts row B.
#[test]
fn a_body_built_from_text_the_plan_no_longer_holds_is_refused() -> Outcome {
    let desk = Desk::open()?;
    let base = desk.held("plan.md")?;
    desk.co("manager").plan(&desk.rewrite(
        HandFile::Plan,
        "# plan\n\n| A | free (developer) |",
        Some(&base),
    ))?;
    let base = desk.held("plan.md")?;
    let both = "# plan\n\n| A | free (developer) |\n| B | dev-2 |";
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, both, Some(&base)))?;
    let reverts = desk.co("manager").plan(&desk.rewrite(
        HandFile::Plan,
        "# plan\n\n| A | dev-3 |",
        Some(&base),
    ));
    assert_eq!(
        reverts.refused(),
        format!(
            "{} plan.md moved since the text your body was built from; read it again and rebuild. Held now (+) \
             against your base (-):\n+| B | dev-2 |",
            desk.task
        )
    );
    assert!(desk.file("plan.md").contains("| B | dev-2 |"));
    Ok(())
}

/// The refusal shows six moved lines and counts the rest, each removed line before the line put in its place.
#[test]
fn a_refusal_shows_six_moved_lines_and_counts_the_rest() -> Outcome {
    let desk = Desk::open()?;
    let rows = |mark: &str| {
        (1..=5)
            .map(|n| format!("| {n} | {mark} |\n"))
            .collect::<String>()
    };
    let base = rows("old");
    desk.co("manager")
        .plan(&desk.rewrite(HandFile::Plan, &rows("new"), None))?;
    let stale = desk.co("manager").plan(&desk.rewrite(
        HandFile::Plan,
        "| 1 | mine |",
        Some(&base),
    ));
    let shown = "-| 1 | old |\n-| 2 | old |\n-| 3 | old |\n-| 4 | old |\n-| 5 | old |\n+| 1 | new |\n… 4 more";
    assert!(stale.refused().ends_with(&format!("(-):\n{shown}")));
    Ok(())
}

/// The tasks own manager or team lead writes, and a session that is no member of the task.
#[test]
fn the_tasks_own_manager_or_team_lead_writes() -> Outcome {
    let desk = Desk::open()?;
    let before = desk.file("plan.md");
    for key in ["developer", "architect", "security-auditor"] {
        assert_eq!(
            desk.co(key)
                .plan(&desk.rewrite(HandFile::Plan, "mine", None))
                .refused(),
            format!(
                "this belongs to manager or team-lead; this session is {key} in {}.",
                desk.task
            )
        );
    }
    assert_eq!(
        desk.co("stranger")
            .plan(&desk.rewrite(HandFile::Plan, "mine", None))
            .refused(),
        format!(
            "session local_stranger is not a member of {}; a member joins it by taking a row: co take {} <row>.",
            desk.task, desk.task
        )
    );
    assert_eq!(desk.file("plan.md"), before);
    Ok(())
}

/// A plan is one of three files and holds text and no credential, with the intake a fourth.
#[test]
fn a_plan_is_one_of_five_files_and_holds_text_and_no_credential() -> Outcome {
    for name in [
        "questions.md",
        "lessons.md",
        "status.md",
        "events.jsonl",
        "../plan.md",
        "threads/plan.md",
    ] {
        let refusal = name
            .parse::<HandFile>()
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert_eq!(
            refusal,
            format!(
                "'{name}' is not one of plan.md, discovery.md, threat-model.md, intake.md, spec.md."
            )
        );
    }
    for file in HandFile::ALL {
        assert_eq!(file.name().parse::<HandFile>()?, file);
    }
    let desk = Desk::open()?;
    let empty = desk
        .co("manager")
        .plan(&desk.rewrite(HandFile::Plan, " \n", None));
    assert_eq!(empty.refused(), "the text is empty.");
    let token = format!("ghp_{}", "a".repeat(36));
    let secret = desk
        .co("manager")
        .plan(&desk.rewrite(HandFile::Plan, &token, None));
    assert_eq!(
        secret.refused(),
        "the text holds a credential (ghp_aa…); task files are pushed to the tasks branch, so remove it."
    );
    Ok(())
}

/// A plan row whose cells differ from its header is refused, as `co plan` wires co-core's checks: each refuses and
/// writes nothing, and the credential scan comes first, so no refusal prints the token. Breaks: drop either check;
/// scan for the credential after them.
#[test]
fn a_misshapen_row_or_an_unread_table_is_refused_after_the_credential_scan() -> Outcome {
    let desk = Desk::open()?;
    let before = desk.file("plan.md");
    let table = |cell: &str| {
        format!(
            "| row | owner | files | state |\n|---|---|---|---|\n| N1. Read `{cell}` first | dev-4 | co | open |\n"
        )
    };
    let split =
        desk.co("manager")
            .plan(&desk.rewrite(HandFile::Plan, &table("a || b"), None));
    assert_eq!(
        split.refused(),
        "a table row's cells differ from its header's: \"N1. Read `a\" has 6 cells and its header 4. Escape a `|` \
         inside a cell as `\\|`."
    );
    let unruled = desk.co("manager").plan(&desk.rewrite(
        HandFile::Plan,
        "| row | owner |\n| N1 | dev-4 |\n",
        None,
    ));
    assert_eq!(
        unruled.refused(),
        "an owner table reads as text, so its rows are never read: \"row\". Put its `|---|` rule on the line under \
         the header, outside a code fence."
    );
    let token = format!("ghp_{}", "a".repeat(36));
    let forged = table(&format!("{token} || b"));
    let secret = desk
        .co("manager")
        .plan(&desk.rewrite(HandFile::Plan, &forged, None))
        .refused();
    assert!(
        secret.contains("credential") && !secret.contains(&token),
        "{secret}"
    );
    assert_eq!(desk.file("plan.md"), before);
    for text in [&table("a \\|\\| b"), "| a | b |\n|---|---|\n| 1 | 2 |\n"] {
        desk.co("manager")
            .plan(&desk.rewrite(HandFile::Plan, text, None))?;
        assert_eq!(desk.file("plan.md"), text);
    }
    let shown = desk.co("manager").plan(&desk.rewrite(
        HandFile::Discovery,
        &table("a || b"),
        None,
    ));
    assert!(shown.is_ok(), "a discovery is no plan table");
    Ok(())
}

/// A free owner cell with notes is refused where the write adds or changes it. Breaks: drop the check, and the
/// noted cell is written; check every row, and the untouched one blocks the write; refuse a closed or a bare row.
#[test]
fn a_free_owner_cell_with_notes_is_refused_where_the_write_adds_or_changes_it() -> Outcome
{
    let desk = Desk::open()?;
    let head = "| row | owner | state |\n|---|---|---|\n";
    let noted = "| A. one | free (developer): dev-2 is busy | open |\n";
    fs::write(desk.path("plan.md"), format!("{head}{noted}"))?;
    for row in [
        "| B. two | free (developer), after A | open |\n",
        "| B. two | free (developer); lead-2 reviews | open |\n",
    ] {
        let added = desk.co("manager").plan(&desk.rewrite(
            HandFile::Plan,
            &format!("{head}{noted}{row}"),
            None,
        ));
        assert_eq!(
            added.refused(),
            "an owner cell starting `free (` holds more than `free (<role>)` in rows B, so neither `co take` nor the \
             offer reaches them. Move the notes into the row's text."
        );
    }
    let edited = format!("{head}{}", noted.replace("one", "one, edited"));
    assert!(
        desk.co("manager")
            .plan(&desk.rewrite(HandFile::Plan, &edited, None))
            .refused()
            .contains("in rows A, so")
    );
    assert_eq!(desk.file("plan.md"), format!("{head}{noted}"));
    for row in [
        "| B. two | free (developer): busy | dropped |\n",
        "| B. two | free (developer) | open |\n",
    ] {
        let text = format!("{head}{noted}{row}");
        let planned =
            desk.co("manager")
                .plan(&desk.rewrite(HandFile::Plan, &text, None))?;
        assert_eq!(desk.file("plan.md"), text);
        assert_eq!(planned.noted_free(), ["A"]);
    }
    Ok(())
}

/// Breaks: name a row the write left as it was, or one whose table has the column; read a discovery's table.
#[test]
fn a_write_names_the_rows_it_opens_in_a_table_without_after() -> Outcome {
    let desk = Desk::open()?;
    let bare = "| task | owner | state |\n|---|---|---|\n| Core | dev-1 | open |\n";
    let unordered = |file: HandFile, text: &str| -> Outcome<Vec<String>> {
        let planned = desk.co("manager").plan(&desk.rewrite(file, text, None))?;
        Ok(planned.unordered())
    };
    assert_eq!(unordered(HandFile::Discovery, bare)?, Vec::<String>::new());
    assert_eq!(unordered(HandFile::Plan, bare)?, ["Core"]);
    let both = format!(
        "{bare}| Api | dev-1 | open |\n\n\
         | task | owner | after | points | state |\n|---|---|---|---|---|\n| Till | dev-1 | Core | 2 | open |\n"
    );
    assert_eq!(unordered(HandFile::Plan, &both)?, ["Api"]);
    Ok(())
}

/// Breaks: read `–` as a word, `none` as an empty cell, name a row the write left as it was, or pass over a table without the column.
#[test]
fn a_write_names_the_rows_that_say_nothing_of_a_feature() -> Outcome {
    let desk = Desk::open()?;
    let named = "| task | owner | feature | state |\n|---|---|---|---|\n| Core | dev-1 |  | open |\n";
    let bare = "\n| task | owner | state |\n|---|---|---|\n| Api | dev-1 | open |\n";
    let silent = |text: &str| -> Outcome<Vec<String>> {
        Ok(desk
            .co("manager")
            .plan(&desk.rewrite(HandFile::Plan, text, None))?
            .featureless())
    };
    assert_eq!(silent(named)?, ["Core"]);
    let more = format!(
        "{named}| Till | dev-1 | none | open |\n| Room | dev-1 | – | open |\n{bare}"
    );
    assert_eq!(silent(&more)?, ["Room", "Api"]);
    Ok(())
}

/// Only the plan's rows are named.
#[test]
fn a_write_names_the_untouched_rows_whose_free_cell_carries_notes() -> Outcome {
    let desk = Desk::open()?;
    let plan = "| task | owner | files it owns | state |\n|---|---|---|---|\n| A. x | dry-developer | `a` | open |\n";
    let noted = "| C. notes | free (developer): after A | `b` | open |\n";
    fs::write(desk.path("plan.md"), format!("{plan}{noted}"))?;
    let planned = desk.co("manager").plan(&desk.rewrite(
        HandFile::Plan,
        &format!("{plan}{noted}| B | x | y | open |\n"),
        None,
    ))?;
    assert_eq!(planned.noted_free(), ["C"]);
    let bare = desk
        .co("manager")
        .plan(&desk.rewrite(HandFile::Plan, plan, None))?;
    assert_eq!(bare.noted_free(), Vec::<String>::new());
    let table = format!("{plan}{noted}");
    let discovery =
        desk.co("manager")
            .plan(&desk.rewrite(HandFile::Discovery, &table, None))?;
    assert_eq!(discovery.noted_free(), Vec::<String>::new());
    Ok(())
}

/// A link at the file or the folder or a folder at the file is refused, through `co plan`: the link is kept and
/// the file it names is untouched.
#[test]
fn a_link_at_the_file_is_refused() -> Outcome {
    let desk = Desk::open()?;
    let outside = desk.outside()?.join("plan.md");
    fs::write(&outside, "theirs\n")?;
    let file = desk.path("plan.md");
    fs::remove_file(&file)?;
    symlink(&outside, &file)?;
    let linked = desk
        .co("manager")
        .plan(&desk.rewrite(HandFile::Plan, "mine", None))
        .refused();
    assert!(
        linked.contains("not a file of the task's own folder"),
        "{linked}"
    );
    assert_eq!(fs::read_to_string(&outside)?, "theirs\n");
    Ok(())
}

/// A file that is no utf8 is refused and kept.
#[test]
fn a_file_that_is_no_utf8_is_refused_and_kept() -> Outcome {
    let desk = Desk::open()?;
    let file = desk.path("plan.md");
    let mut held = fs::read(&file)?;
    held.extend_from_slice(b"caf\xe9\n");
    fs::write(&file, &held)?;
    let refusal = desk
        .co("manager")
        .plan(&desk.rewrite(HandFile::Plan, "Caf\u{e9}", None))
        .refused();
    assert!(refusal.contains("plan.md is not UTF-8"), "{refusal}");
    assert_eq!(fs::read(&file)?, held);
    Ok(())
}

/// The plan of a paused task is kept up, but gives no row to anybody. Breaks: judge the owners without the text held
/// now, and the state of a row in work can't be written; judge the task's members alone, and a member of the staff gets
/// a row.
#[test]
fn a_plan_of_a_paused_task_gives_no_row() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-9", "developer", "claude")?;
    desk.hire("dev-8", "developer", "claude")?;
    let plan = |cart: &str, till: &str| {
        format!(
            "| row | owner | state |\n|---|---|---|\n| Cart | {cart} |\n| Till | {till} |\n"
        )
    };
    let write = |text: &str| {
        desk.co("manager")
            .plan(&desk.rewrite(HandFile::Plan, text, None))
    };
    write(&plan("dev-9 | open", "dev-8 | open"))?;
    desk.write_as(
        "manager",
        Paused {
            word: "W-0001".parse()?,
        },
    )?;

    let kept = plan("dev-9 | open", "free (developer) | open");
    write(&kept)?;
    for given in [
        plan("dev-9, dev-8 | open", "free (developer) | open"),
        plan("dev-9 | open", "dev-8 | open"),
    ] {
        let refused = write(&given).refused();
        assert!(
            refused.contains("W-0001") && refused.contains("to dev-8"),
            "{refused}"
        );
    }
    assert_eq!(desk.file("plan.md"), kept);
    Ok(())
}

/// A plan gives a piece to a member with nothing in work alone, and names those who are free. Breaks: ask the plan that is
/// written and not the one that stands; refuse a row of the feature in hand; or name the busy one as free.
#[test]
fn a_plan_gives_a_piece_to_nobody_at_work() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-9", "developer", "claude")?;
    desk.hire("dev-8", "developer", "claude")?;
    let plan = |rows: &[(&str, &str, &str)]| {
        let rows = rows.iter().map(|(row, feature, owner)| {
            format!("| {row} | {feature} | {owner} | 1 | open |\n")
        });
        format!(
            "| row | feature | owner | points | state |\n|---|---|---|---|---|\n{}",
            rows.collect::<String>()
        )
    };
    let write = |text: &str| {
        desk.co("manager")
            .plan(&desk.rewrite(HandFile::Plan, text, None))
    };
    let spec = "| name | feature | state |\n|---|---|---|\n| Buy | A basket is paid. | |\n| Pay | A till takes coins. | |\n";
    fs::write(desk.path("spec.md"), spec)?;
    let cart = ("Cart", "Buy", "dev-9 (took; was free (developer))");
    fs::write(desk.path("plan.md"), plan(&[cart]))?;

    for owner in ["dev-9", "only dev-9"] {
        let refused = write(&plan(&[cart, ("Till", "Pay", owner)])).refused();
        for says in [
            "Till to dev-9",
            "Cart in work",
            "Free now: dev-8.",
            "`free (developer)`",
        ] {
            assert!(refused.contains(says), "{says}: {refused}");
        }
    }
    write(&plan(&[cart, ("Till", "Pay", "free (developer)")]))?;
    write(&plan(&[cart, ("Till", "Buy", "dev-9")]))?;
    write(&plan(&[
        cart,
        ("Till", "Pay", "only dev-8"),
        ("Basket", "Buy", "only dev-9"),
    ]))?;
    Ok(())
}

/// Breaks: give a piece to a member whose run goes on; give none to one whose only row waits for an answer; or leave such a
/// member out of those who are free.
#[test]
fn a_plan_gives_a_piece_to_a_member_whose_row_waits() -> Outcome {
    let desk = Desk::open()?;
    for key in ["dev-9", "dev-8"] {
        desk.hire(key, "developer", "claude")?;
    }
    let plan = |rows: &str| {
        format!("| row | owner | points | state |\n|---|---|---|---|\n{rows}")
    };
    let begun = "| Cart | dev-9 (took; was free (developer)) | 1 | open |\n\
                 | Shelf | dev-8 (took; was free (developer)) | 1 | open |\n";
    fs::write(desk.path("plan.md"), plan(begun))?;
    let give = |to: &str| {
        let text = plan(&format!("{begun}| Till | {to} | 1 | open |\n"));
        desk.co("manager")
            .plan(&desk.rewrite(HandFile::Plan, &text, None))
    };
    let refused = give("dev-9").refused();
    assert!(refused.contains("No developer is free now"), "{refused}");
    desk.runs_for("dev-9", Some("Cart"))?;
    assert_eq!(give("dev-9").refused(), refused, "a run frees nobody");
    desk.asks_for("dev-9", Some("Cart"))?;
    let refused = give("dev-8").refused();
    assert!(refused.contains("Free now: dev-9."), "{refused}");
    give("dev-9")?;
    Ok(())
}

/// A row that the plan means for a member keeps it from a free one of another feature alone. Breaks: let it keep the member
/// from a free row of its own feature too; or from none.
#[test]
fn a_row_meant_for_a_member_leaves_it_the_free_ones_of_its_feature() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-9", "developer", "claude")?;
    let spec = "| name | feature | state |\n|---|---|---|\n| Buy | A basket is paid. | |\n| Pay | A till takes coins. | |\n";
    fs::write(desk.path("spec.md"), spec)?;
    let plan = "| row | feature | owner | points | state |\n|---|---|---|---|---|\n\
                | Cart | Buy | dev-9 | 1 | open |\n\
                | Till | Buy | free (developer) | 1 | open |\n\
                | Coin | Pay | free (developer) | 1 | open |\n";
    fs::write(desk.path("plan.md"), plan)?;
    let take = |row: &str| {
        let wanted = Wanted {
            rows: vec![row.to_owned()],
            said: TakeSaid {
                alone: Some("the test's".to_owned()),
                ..TakeSaid::default()
            },
            ..Wanted::default()
        };
        desk.co("dev-9").take(desk.id(), wanted)
    };
    let refused = take("Coin").refused();
    assert!(refused.contains("Cart"), "{refused}");
    assert_eq!(take("Till")?.row.id(), "Till");
    Ok(())
}

/// A member at work takes no other row, of its feature neither; once its own is handed in, one that waits for that too.
/// Breaks: let the feature count while its row is in work; let a row go that waits for one of another member's, or for one
/// of the same name in another task; or ask for the first row of a take alone.
#[test]
fn a_member_at_work_takes_no_other_row_of_its_feature() -> Outcome {
    let desk = Desk::open()?;
    for name in ["dev-8", "dev-9"] {
        desk.hire(name, "developer", "claude")?;
    }
    let spec = "| name | feature | state |\n|---|---|---|\n| Buy | A basket is paid. | |\n| Pay | A till takes coins. | |\n";
    fs::write(desk.path("spec.md"), spec)?;
    let page: TaskId = desk.open_task("The page")?.parse()?;
    let theirs = "| row | owner | points | state |\n|---|---|---|---|\n| Cart | free (developer) | 1 | open |\n";
    let mut other = desk.rewrite(HandFile::Plan, theirs, None);
    other.task_id = &page;
    desk.co("manager").plan(&other)?;
    let abroad = format!("{page} Cart");
    let rows = [
        ("Cart", "Buy", ""),
        ("Till", "Buy", ""),
        ("Basket", "Buy", "Cart"),
        ("Coin", "Pay", ""),
        ("Theirs", "Buy", ""),
        ("Later", "Buy", "Cart, Theirs"),
        ("Change", "Pay", "Cart"),
        ("Abroad", "Buy", abroad.as_str()),
    ];
    let rows = rows.map(|(id, feature, after)| {
        format!("| {id} | {feature} | free (developer) | {after} | 1 | open |\n")
    });
    let head =
        "| row | feature | owner | after | points | state |\n|---|---|---|---|---|---|\n";
    fs::write(desk.path("plan.md"), format!("{head}{}", rows.concat()))?;
    let take = |name: &str, rows: &[&str]| {
        let wanted = Wanted {
            rows: rows.iter().map(|&row| row.to_owned()).collect(),
            said: TakeSaid {
                alone: Some("the test's".to_owned()),
                ..TakeSaid::default()
            },
            ..Wanted::default()
        };
        desk.co(name)
            .take(desk.id(), wanted)
            .map(|took| took.row.id().to_owned())
    };
    let waits = format!("row Basket of {} waits for `Cart`.", desk.id());
    assert!(take("dev-9", &["Basket"]).refused().contains(&waits));
    assert_eq!(take("dev-9", &["Cart"])?, "Cart");
    let both = take("dev-9", &["Till", "Coin"]).refused();
    assert!(both.contains("Cart in work"), "Coin beside Till: {both}");
    let till = take("dev-9", &["Till"]).refused();
    assert!(till.contains("Cart in work"), "{till}");
    desk.stand(&["Cart"], &Next::Approve(Vec::new()))?;
    for (name, row) in [("dev-8", "Theirs"), ("dev-9", "Basket")] {
        assert_eq!(take(name, &[row])?, row);
    }
    let waits = format!("waits for `{abroad}`");
    for (row, says) in [
        ("Later", "waits for `Cart`, `Theirs`"),
        ("Change", "waits for `Cart`"),
        ("Abroad", waits.as_str()),
    ] {
        let refused = take("dev-9", &[row]).refused();
        assert!(refused.contains(says), "{row}: {refused}");
    }
    Ok(())
}
