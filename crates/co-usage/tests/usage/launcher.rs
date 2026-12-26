//! A member in agy runs under `co harness run`: its launcher writes each turn's tokens to `usage.jsonl`.

use std::{
    fs::{
        self,
        File,
    },
    time::{
        Duration,
        UNIX_EPOCH,
    },
};

use co_core::{
    CliTokens,
    Presence,
};
use co_usage::{
    Ask,
    TurnLine,
};
use serde::Serialize;

use crate::fixture::{
    Company,
    Counts,
    Log,
    Mail,
    PR_9,
    Spent,
    SpentTokens,
    co,
    standing,
};

/// A launcher's `record.json`, by the field the tally reads.
#[derive(Serialize)]
struct Record {
    busy: bool,
}

/// A member in agy on the staff, and two messages: one asks it to fix PR 9, the other goes to someone else.
fn neon() -> (Company, Ask) {
    let company = Company::new();
    Log(company.places().messages.join("events.jsonl")).write(&[
        Mail::sent(
            "M-0011",
            "local_l",
            &["local_moss-1"],
            &format!("Fix {PR_9}."),
        ),
        Mail::sent("M-0012", "local_l", &["local_l"], "T-0001 is yours."),
    ]);
    let mut ask = co();
    ask.staff = Some(vec![standing("local_moss-1", "developer")]);
    (company, ask)
}

/// A one-word turn as agy reports it, asked by the messages `asked`.
fn one_word(at: &str, asked: &[&str]) -> Spent {
    Spent::of(
        at,
        "gemini-4-neon-high",
        asked,
        SpentTokens {
            input: 9000,
            output: 20,
            ..SpentTokens::default()
        },
    )
}

#[test]
fn a_recorded_turn_costs_its_known_total_on_the_task_its_summoned_message_names() {
    let (company, ask) = neon();
    Log(company.launcher("moss-1").join("usage.jsonl")).write(&[
        one_word("2026-11-01T12:00:00Z", &["M-0011"]),
        Spent::of(
            "2026-11-01T12:05:00Z",
            "gemini-4-neon-high",
            &["M-0012"],
            SpentTokens {
                cache_read: 1_000_000,
                ..SpentTokens::default()
            },
        ),
    ]);
    let document = company.answer(&ask);
    // 9,000 input at $3 and 20 output at $15 per million, on the task of PR 9.
    assert_eq!(document.member_usd("T-0003", "local_moss-1"), 0.0273);
    // A message to someone else is no request of this member's: its cache reads, at $0.15, count for no task.
    assert_eq!(document.untied["local_moss-1"].usd, 0.15);
    assert!(document.live["local_moss-1"].focus.is_empty());
}

#[test]
fn a_codex_members_turn_costs_astras_price_on_its_task() {
    // A Codex member's launcher writes `usage.jsonl` as an agy member's does.
    let (company, mut ask) = neon();
    if let Some(staff) = ask.staff.as_mut() {
        staff.push(standing("local_amber-1", "developer"));
    }
    Log(company.places().messages.join("events.jsonl")).write(&[Mail::sent(
        "M-0013",
        "local_l",
        &["local_amber-1"],
        &format!("Fix {PR_9}."),
    )]);
    let turn = TurnLine {
        at: "2026-11-01T12:00:00Z"
            .parse()
            .unwrap_or_else(|e| panic!("{e}")),
        model: "gpt-6.3-astra".to_owned(),
        asked: vec!["M-0013".to_owned()],
        tokens: CliTokens {
            input: 10_000,
            cache_read: 100_000,
            output: 2_000,
        },
    };
    let written = turn.add_to(&company.launcher("amber-1"));
    written.unwrap_or_else(|e| panic!("{e}"));
    // 10,000 input at $8, 100,000 cached at $0.40 and 2,000 output at $40 per million, on the task of PR 9.
    assert_eq!(
        company.answer(&ask).member_usd("T-0003", "local_amber-1"),
        0.2
    );
}

#[test]
fn a_harness_member_reads_busy_from_its_turns_start_and_idle_from_its_end() {
    // A harness member has no Claude process record: the launcher's record says whether it is mid-turn.
    let (company, mut ask) = neon();
    let folder = company.launcher("moss-1");
    Log(folder.join("usage.jsonl"))
        .write(&[one_word("2026-11-01T12:00:00Z", &["M-0011"])]);
    let ended = (Some("2026-11-01T12:00:00Z"), vec!["T-0003".to_owned()]);
    // 2026-11-01T12:30:00Z.
    let started = UNIX_EPOCH + Duration::from_secs(1_793_536_200);
    for (state, record, busy, (since, focus)) in [
        (
            Presence::Working,
            Some(true),
            true,
            (Some("2026-11-01T12:30:00Z"), Vec::new()),
        ),
        // The turn ended after `co staff list` read it working: the record's end save says so.
        (Presence::Working, Some(false), false, ended.clone()),
        (Presence::Working, None, false, ended.clone()),
        (Presence::Idle, Some(true), false, ended.clone()),
    ] {
        let file = folder.join("record.json");
        if file.exists() {
            fs::remove_file(&file).unwrap_or_else(|e| panic!("{e}"));
        }
        if let Some(busy) = record {
            fs::write(
                &file,
                serde_json::to_string(&Record { busy }).unwrap_or_else(|e| panic!("{e}")),
            )
            .unwrap_or_else(|e| panic!("{e}"));
            File::options()
                .write(true)
                .open(&file)
                .and_then(|written| written.set_modified(started))
                .unwrap_or_else(|e| panic!("{e}"));
        }
        if let Some(staff) = ask.staff.as_mut() {
            staff[0].state = state;
        }
        let document = company.answer(&ask);
        let live = &document.live["local_moss-1"];
        assert_eq!(
            (live.busy, live.since.as_deref(), &live.focus),
            (busy, since, &focus),
            "{state}, {record:?}"
        );
    }
}

#[test]
fn a_line_of_no_turns_shape_counts_nothing_and_the_lines_around_it_still_count() {
    // A launcher sums agy's counts, which a member's harness prints: lines of other shapes, a 400-digit
    // count, text and fraction counts, a text `asked`.
    let (company, ask) = neon();
    company.copy(
        "launcher-malformed.jsonl",
        &company.launcher("moss-1").join("usage.jsonl"),
    );
    let document = company.answer(&ask);
    assert_eq!(document.member_usd("T-0003", "local_moss-1"), 0.0273);
    assert!(!document.untied.contains_key("local_moss-1"));
}

#[test]
fn the_counted_history_joins_the_members_total_and_the_record_starts_after_it() {
    // A member's calls of two days up to the cutoff, with a line of no row's shape between the rows.
    let (company, ask) = neon();
    company.copy("api-history.jsonl", &company.places().history);
    Log(company.launcher("moss-1").join("usage.jsonl")).write(&[
        Spent::of(
            "2026-12-13T23:40:00Z",
            "gemini-4-neon-high",
            &[],
            SpentTokens {
                input: 1_000_000,
                ..SpentTokens::default()
            },
        ),
        // The cutoff's own second, before it as an instant and after it as text.
        Spent::of(
            "2026-12-13T23:43:30Z",
            "gemini-4-neon-high",
            &[],
            SpentTokens {
                input: 1_000_000,
                ..SpentTokens::default()
            },
        ),
        one_word("2026-12-13T23:44:00Z", &["M-0011"]),
    ]);
    let document = company.answer(&ask);
    // Input at $3, cache reads at $0.15, output at $15 per million: $25.50 on 12-12 and $42 on 12-13.
    assert_eq!(document.untied["local_moss-1"].usd, 67.5);
    // A row closing 12-12 at 12-13's midnight is 12-12's.
    assert_eq!((document.days["2026-12-12"] * 100.0).round() / 100.0, 25.5);
    assert_eq!(document.member_usd("T-0003", "local_moss-1"), 0.0273);
}
