//! `co plan`: a task's own manager or team lead writes its hand files whole, and a body
//! built from text the file no longer holds is refused.

use std::fs;
use std::os::unix::fs::symlink;

use co_review::plan::{HandFile, Rewrite};
use jiff::civil::date;

use crate::fixture::{Desk, Outcome, Refused};

/// A plan is written whole and its diff printed.
#[test]
fn a_plan_is_written_whole_and_its_diff_printed() -> Outcome {
    let desk = Desk::open()?;
    let base = desk.held("plan.md")?;
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, "# plan\n\n| a |\n| b |", Some(&base)))?;
    assert_eq!(desk.file("plan.md"), "# plan\n\n| a |\n| b |\n");
    let base = desk.held("plan.md")?;
    let planned = desk
        .co("manager")
        .plan(&desk.rewrite(HandFile::Plan, "# plan\n\n| a |\n| c |\n", Some(&base)))?;
    assert_eq!(
        planned.diff(),
        "--- plan.md before\n+++ plan.md\n@@ -1,4 +1,4 @@\n # plan\n \n | a |\n-| b |\n+| c |\n"
    );
    let base = desk.held("plan.md")?;
    let same = desk
        .co("manager")
        .plan(&desk.rewrite(HandFile::Plan, "# plan\n\n| a |\n| c |", Some(&base)))?;
    assert_eq!(same.diff(), "");
    let keys = desk
        .co("team-lead")
        .plan(&desk.rewrite(HandFile::ThreatModel, "Keys", Some("")))?;
    assert!(keys.diff().contains("\n+Keys"), "{}", keys.diff());
    let base = desk.held("discovery.md")?;
    let options = desk
        .co("team-lead")
        .plan(&desk.rewrite(HandFile::Discovery, "Options", Some(&base)))?;
    assert!(options.diff().contains("\n+Options"), "{}", options.diff());
    Ok(())
}

/// A file whose line ends change shows every changed line, so a write over a CRLF file never reads as "holds this
/// text". Break: diff the lines without their ends.
#[test]
fn a_write_that_changes_only_line_ends_shows_them() -> Outcome {
    let desk = Desk::open()?;
    desk.co("manager")
        .plan(&desk.rewrite(HandFile::Plan, "# plan\r\n\r\n| A | x |\r\n", None))?;
    let planned = desk
        .co("manager")
        .plan(&desk.rewrite(HandFile::Plan, "# plan\n\n| A | x |\n", None))?;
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
    desk.co("manager")
        .plan(&desk.rewrite(HandFile::Plan, "# plan\r\n\r\n| A | x |\r\n", Some(&base)))?;
    let shown = desk.held("plan.md")?.replace("\r\n", "\n");
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, "# plan\n\n| A | y |", Some(&shown)))?;
    assert_eq!(desk.file("plan.md"), "# plan\n\n| A | y |\n");
    Ok(())
}

/// Two writers read plan.md and the first writes; the
/// second's body would revert its row. Break: drop the base check, and the second write reverts row B.
#[test]
fn a_body_built_from_text_the_plan_no_longer_holds_is_refused() -> Outcome {
    let desk = Desk::open()?;
    let base = desk.held("plan.md")?;
    desk.co("manager")
        .plan(&desk.rewrite(HandFile::Plan, "# plan\n\n| A | free (developer) |", Some(&base)))?;
    let base = desk.held("plan.md")?;
    let both = "# plan\n\n| A | free (developer) |\n| B | dev-2 |";
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, both, Some(&base)))?;
    let reverts = desk
        .co("manager")
        .plan(&desk.rewrite(HandFile::Plan, "# plan\n\n| A | dev-3 |", Some(&base)));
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
    let rows = |mark: &str| (1..=5).map(|n| format!("| {n} | {mark} |\n")).collect::<String>();
    let base = rows("old");
    desk.co("manager")
        .plan(&desk.rewrite(HandFile::Plan, &rows("new"), None))?;
    let stale = desk
        .co("manager")
        .plan(&desk.rewrite(HandFile::Plan, "| 1 | mine |", Some(&base)));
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
            desk.co(key).plan(&desk.rewrite(HandFile::Plan, "mine", None)).refused(),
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
fn a_plan_is_one_of_four_files_and_holds_text_and_no_credential() -> Outcome {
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
            format!("'{name}' is not one of plan.md, discovery.md, threat-model.md, intake.md.")
        );
    }
    for file in HandFile::ALL {
        assert_eq!(file.name().parse::<HandFile>()?, file);
    }
    let desk = Desk::open()?;
    let empty = desk.co("manager").plan(&desk.rewrite(HandFile::Plan, " \n", None));
    assert_eq!(empty.refused(), "the text is empty.");
    let token = format!("ghp_{}", "a".repeat(36));
    let secret = desk.co("manager").plan(&desk.rewrite(HandFile::Plan, &token, None));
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
        format!("| row | owner | files | state |\n|---|---|---|---|\n| N1. Read `{cell}` first | dev-4 | co | open |\n")
    };
    let split = desk
        .co("manager")
        .plan(&desk.rewrite(HandFile::Plan, &table("a || b"), None));
    assert_eq!(
        split.refused(),
        "a table row's cells differ from its header's: \"N1. Read `a\" has 6 cells and its header 4. Escape a `|` \
         inside a cell as `\\|`."
    );
    let unruled = desk
        .co("manager")
        .plan(&desk.rewrite(HandFile::Plan, "| row | owner |\n| N1 | dev-4 |\n", None));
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
    assert!(secret.contains("credential") && !secret.contains(&token), "{secret}");
    assert_eq!(desk.file("plan.md"), before);
    for text in [&table("a \\|\\| b"), "| a | b |\n|---|---|\n| 1 | 2 |\n"] {
        desk.co("manager").plan(&desk.rewrite(HandFile::Plan, text, None))?;
        assert_eq!(desk.file("plan.md"), text);
    }
    let shown = desk
        .co("manager")
        .plan(&desk.rewrite(HandFile::Discovery, &table("a || b"), None));
    assert!(shown.is_ok(), "a discovery is no plan table");
    Ok(())
}

/// A free owner cell with notes is refused where the write adds or changes it. Breaks: drop the check, and the
/// noted cell is written; check every row, and the untouched one blocks the write; refuse a closed or a bare row.
#[test]
fn a_free_owner_cell_with_notes_is_refused_where_the_write_adds_or_changes_it() -> Outcome {
    let desk = Desk::open()?;
    let head = "| row | owner | state |\n|---|---|---|\n";
    let noted = "| A. one | free (developer): dev-2 is busy | open |\n";
    fs::write(desk.path("plan.md"), format!("{head}{noted}"))?;
    for row in [
        "| B. two | free (developer), after A | open |\n",
        "| B. two | free (developer); lead-2 reviews | open |\n",
    ] {
        let added = desk
            .co("manager")
            .plan(&desk.rewrite(HandFile::Plan, &format!("{head}{noted}{row}"), None));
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
        "| B. two | free (developer): busy | done |\n",
        "| B. two | free (developer) | open |\n",
        "| B. two | dev-4 (took; was free (developer)) | open |\n",
    ] {
        let text = format!("{head}{noted}{row}");
        let planned = desk.co("manager").plan(&desk.rewrite(HandFile::Plan, &text, None))?;
        assert_eq!(desk.file("plan.md"), text);
        assert_eq!(planned.noted_free(), ["A"]);
    }
    Ok(())
}

/// A second row of a name is refused with both lines while one of the two is open; two the plan already held stay
/// writable.
#[test]
fn a_second_row_of_one_name_is_refused_with_both_lines() -> Outcome {
    let desk = Desk::open()?;
    let head = "| row | owner | state |\n|---|---|---|\n";
    let done = "| **Waits: one per session** | dev-1 | done |\n";
    let open = "| **Waits: the longest** | dev-2 | open |\n";
    fs::write(desk.path("plan.md"), format!("{head}{done}"))?;
    let both = format!("{head}{done}{open}");
    let added = desk.co("manager").plan(&desk.rewrite(HandFile::Plan, &both, None));
    assert_eq!(
        added.refused(),
        "two rows of one name, which is a label's first word: Waits: line 3 \"**Waits: one per session**\", line 4 \
         \"**Waits: the longest**\". Give one of them another first word."
    );
    assert_eq!(desk.file("plan.md"), format!("{head}{done}"));

    let closed = format!("{head}{done}{}", open.replace("open", "done"));
    desk.co("manager").plan(&desk.rewrite(HandFile::Plan, &closed, None))?;

    fs::write(desk.path("plan.md"), &both)?;
    let edited = both.replace("the longest", "the ten longest");
    desk.co("manager").plan(&desk.rewrite(HandFile::Plan, &edited, None))?;
    assert_eq!(desk.file("plan.md"), edited);
    Ok(())
}

/// Breaks: say the untouched row's day again at each write; compare with `today` inclusive, and a day whose pass is over
/// is promised; say nothing of a day with no year; read a discovery's table.
#[test]
fn a_plan_write_says_what_becomes_of_each_day_its_new_rows_are_due() -> Outcome {
    let desk = Desk::open()?;
    let head = "| row | owner | state |\n|---|---|---|\n| A. one, due 2026-12-30 | dev-1 | open |\n";
    fs::write(desk.path("plan.md"), head)?;
    let text = format!(
        "{head}| B. two, due 2026-12-25 | dev-1 | open |\n| C. three, due 2026-12-24 | dev-1 | done |\n\
         | D. four, due 12-26 | dev-1 | open |\n| E. five, due 2026-12-25 | dev-1 | dropped |\n"
    );
    let planned = desk.co("manager").plan(&desk.rewrite(HandFile::Plan, &text, None))?;
    assert_eq!(
        planned.dated(date(2026, 12, 24)),
        [
            "B rings on 2026-12-25",
            "C never rings on 2026-12-24: the day is not after today",
            "D never rings on 12-26: write the day whole, as `due 2026-12-24`",
        ]
    );
    let discovery = desk
        .co("manager")
        .plan(&desk.rewrite(HandFile::Discovery, &text, None))?;
    assert_eq!(discovery.dated(date(2026, 12, 24)), Vec::<String>::new());
    Ok(())
}

/// Only the plan's rows are named.
#[test]
fn a_write_names_the_untouched_rows_whose_free_cell_carries_notes() -> Outcome {
    let desk = Desk::open()?;
    let plan = "| task | owner | files it owns |\n|---|---|---|\n| A. x | dry-developer | `a` |\n";
    let noted = "| C. notes | free (developer): after A | `b` |\n";
    fs::write(desk.path("plan.md"), format!("{plan}{noted}"))?;
    let planned =
        desk.co("manager")
            .plan(&desk.rewrite(HandFile::Plan, &format!("{plan}{noted}| B | x | y |\n"), None))?;
    assert_eq!(planned.noted_free(), ["C"]);
    let bare = desk.co("manager").plan(&desk.rewrite(HandFile::Plan, plan, None))?;
    assert_eq!(bare.noted_free(), Vec::<String>::new());
    let table = format!("{plan}{noted}");
    let discovery = desk
        .co("manager")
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
    assert!(linked.contains("not a file of the task's own folder"), "{linked}");
    assert_eq!(fs::read_to_string(&outside)?, "theirs\n");
    Ok(())
}

/// The folder comes from a task id.
#[test]
fn the_folder_comes_from_a_task_id() -> Outcome {
    let desk = Desk::open()?;
    let there = format!("../{}", desk.task);
    let plan = Rewrite {
        task_id: &there,
        file: HandFile::Plan,
        text: "mine",
        base: None,
    };
    assert!(
        desk.co("manager")
            .plan(&plan)
            .refused()
            .starts_with(&format!("no task ../{}", desk.task))
    );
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
