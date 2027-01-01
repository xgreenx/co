//! A member's spend stays in the total once its process is gone and its `co` rows name no Claude id.

use std::{
    collections::BTreeMap,
    fs,
};

use co_core::{
    FormerName,
    SessionRecord,
};
use co_store::{
    board::Listed,
    stamp::UtcDay,
};
use co_usage::{
    Prices,
    Tokens,
    document::Ask,
    tokens::round4,
};
use jiff::{
    Timestamp,
    civil::date,
};

use crate::fixture::{
    Company,
    Counts,
    Line,
    Log,
    MODEL,
    Mail,
    carried,
    listed,
    seat,
};

/// Two developers on one task, and the message log: local_a sent a message, local_l sent one to both and both read it,
/// local_b sent one, and one more went to each of them, which read it, local_a twice.
fn company() -> (Company, Ask) {
    let company = Company::new();
    Log(company.places().messages.join("0001.jsonl")).write(&[
        Mail::sent("M-0100", "local_a", &["local_l"], ""),
        Mail::sent("M-0101", "local_l", &["local_a", "local_b"], ""),
        Mail::read("M-0101", "local_a"),
        Mail::read("M-0101", "local_b"),
        Mail::sent("M-0102", "local_b", &["local_l"], ""),
        Mail::sent("M-0103", "local_l", &["local_a"], ""),
        Mail::read("M-0103", "local_a"),
        Mail::read("M-0103", "local_a"),
        Mail::sent("M-0104", "local_l", &["local_b"], ""),
        Mail::read("M-0104", "local_b"),
    ]);
    let ask = Ask {
        tasks: vec![Listed {
            members: vec![seat("local_a", "developer"), seat("local_b", "developer")],
            ..listed("T-0001")
        }],
        staff: Some(Vec::new()),
        since: None,
    };
    (company, ask)
}

#[test]
fn a_member_whose_transcript_sent_a_logged_message_keeps_its_spend() {
    let (company, ask) = company();
    let mut lines = vec![
        Line::user("Start on T-0001", "12:00").stamped("2026-11-01T10:00:00Z"),
        Line::assistant("a1", 1, vec![], "").stamped("2026-11-01T10:01:00Z"),
    ];
    lines.extend(Line::send(
        "s1",
        "bin/co msg send lead-1 --body-file x < /dev/null",
        "sent M-0100 to lead-1: lead-1\n",
        "2026-11-01T10:02:00Z",
    ));
    company.transcript("ca").write(&lines);
    // Another transcript prints the same line from the log and marks a message two members read: neither ties it.
    let mut other = vec![
        Line::user("Start on T-0001", "12:00").stamped("2026-11-01T11:00:00Z"),
        Line::assistant("x1", 2, vec![], "").stamped("2026-11-01T11:01:00Z"),
    ];
    other.extend(Line::send(
        "s2",
        "bin/co msg inbox --all | grep 'sent M-0100'",
        "sent M-0100 to lead-1: lead-1\n",
        "2026-11-01T11:02:00Z",
    ));
    other.extend(Line::send(
        "s3",
        "bin/co msg read M-0101",
        "",
        "2026-11-01T11:03:00Z",
    ));
    company.transcript("cx").write(&other);

    let document = company.answer(&ask);
    assert_eq!(
        (
            document.member_input("T-0001", "local_a"),
            document.member_input("T-0001", "local_b")
        ),
        (1, 0)
    );
}

/// A message a hook carried ties the transcript to the member that read it; one its text quotes does not. Break: take
/// the ids of `co msg read` alone, and the session is nobody's; take every id the hook's text names, and it is as much
/// local_b's as local_a's.
#[test]
fn a_transcript_a_hook_carried_a_message_to_belongs_to_the_member_that_read_it() {
    let (company, ask) = company();
    let quoting = format!("Go on.\n{}", carried("M-0104", "Yours next."));
    company.transcript("ca").write(&[
        Line::user("Start on T-0001", "10:00"),
        Line::assistant("a1", 1, vec![], "10:01"),
        Line::added(&carried("M-0103", &quoting), "10:02"),
    ]);

    let document = company.answer(&ask);

    assert_eq!(document.member_input("T-0001", "local_a"), 1);
    assert_eq!(document.member_input("T-0001", "local_b"), 0);
}

#[test]
fn a_transcript_whose_sends_split_evenly_between_two_members_is_tied_to_neither() {
    let (company, ask) = company();
    let mut lines = vec![
        Line::user("Start on T-0001", "12:00").stamped("2026-11-01T10:00:00Z"),
        Line::assistant("m1", 1, vec![], "").stamped("2026-11-01T10:01:00Z"),
    ];
    lines.extend(Line::send(
        "s1",
        "bin/co msg send lead-1 --body-file x",
        "sent M-0100 to lead-1: lead-1\n",
        "2026-11-01T10:02:00Z",
    ));
    lines.extend(Line::send(
        "s2",
        "bin/co msg send lead-1 --body-file y",
        "sent M-0102 to lead-1: lead-1\n",
        "2026-11-01T10:03:00Z",
    ));
    company.transcript("cm").write(&lines);

    let document = company.answer(&ask);
    assert_eq!(
        (
            document.member_input("T-0001", "local_a"),
            document.member_input("T-0001", "local_b")
        ),
        (0, 0)
    );
}

#[test]
fn a_member_seen_running_once_keeps_its_spend_after_its_process_stops() {
    let (company, ask) = company();
    company.transcript("cb").write(&[
        Line::user("Start on T-0001", "12:00").stamped("2026-11-01T10:00:00Z"),
        Line::assistant("b1", 4, vec![], "").stamped("2026-11-01T10:01:00Z"),
    ]);
    company.running("cb", "local_b", None);
    assert_eq!(company.answer(&ask).member_input("T-0001", "local_b"), 4);

    fs::remove_file(company.places().sessions.0.join("1.json"))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(company.answer(&ask).member_input("T-0001", "local_b"), 4);

    // The same app restarts under a new Claude session: both sessions' spend stays.
    company.transcript("cb2").write(&[
        Line::user("Go on with T-0001", "12:00").stamped("2026-11-02T10:00:00Z"),
        Line::assistant("b2", 8, vec![], "").stamped("2026-11-02T10:01:00Z"),
    ]);
    company.running("cb2", "local_b", None);
    assert_eq!(company.answer(&ask).member_input("T-0001", "local_b"), 12);
}

/// Break: give the transcript to who sent most of its messages too, where another member went on in that one's conversation, and
/// it counts twice.
#[test]
fn a_conversation_that_another_member_goes_on_in_counts_for_that_one_alone() {
    let (company, ask) = company();
    let mut lines = vec![
        Line::user("Start on T-0001", "12:00").stamped("2026-11-01T10:00:00Z"),
        Line::assistant("b1", 4, vec![], "").stamped("2026-11-01T10:01:00Z"),
    ];
    lines.extend(Line::send(
        "s1",
        "bin/co msg send lead-1 --body-file x",
        "sent M-0100 to lead-1: lead-1\n",
        "2026-11-01T10:02:00Z",
    ));
    company.transcript("cb").write(&lines);
    company.running("cb", "local_b", None);
    let document = company.answer(&ask);
    assert_eq!(document.member_input("T-0001", "local_a"), 0);
    assert_eq!(
        document.input("T-0001"),
        document.member_input("T-0001", "local_b")
    );
}

#[test]
fn a_conversation_its_process_left_counts_for_its_member() {
    let (company, ask) = company();
    company.transcript("cb").write(&[
        Line::user("Start on T-0001", "12:00").stamped("2026-11-01T10:00:00Z"),
        Line::assistant("b1", 4, vec![], "").stamped("2026-11-01T10:01:00Z"),
    ]);
    company.transcript("cb2").write(&[
        Line::user("Go on with T-0001", "12:00").stamped("2026-11-02T10:00:00Z"),
        Line::assistant("b2", 8, vec![], "").stamped("2026-11-02T10:01:00Z"),
    ]);
    let cleared = SessionRecord {
        former_names: vec![FormerName {
            session_id: Some("cb".to_owned()),
        }],
        ..company.running("cb2", "local_b", None)
    };
    company.record(&cleared);
    assert_eq!(company.answer(&ask).member_input("T-0001", "local_b"), 12);
}

/// The daemon and `co staff list` read a session as running by the same rule.
#[test]
fn a_record_whose_process_it_does_not_prove_runs_nothing() {
    let (company, ask) = company();
    company.transcript("cb").write(&[
        Line::user("Start on T-0001", "12:00").stamped("2026-11-01T10:00:00Z"),
        Line::assistant("b1", 4, vec![], "").stamped("2026-11-01T10:01:00Z"),
    ]);
    let own = company.running("cb", "local_b", Some("busy"));
    for start in [None, Some("Sun Nov  1 10:00:00 2026".to_owned())] {
        company.record(&SessionRecord {
            proc_start: start.clone(),
            ..own.clone()
        });
        let document = company.answer(&ask);
        assert_eq!(
            (
                document.live["local_b"].busy,
                document.member_input("T-0001", "local_b")
            ),
            (false, 0),
            "started {start:?}"
        );
    }

    company.record(&own);
    let document = company.answer(&ask);
    assert_eq!(
        (
            document.live["local_b"].busy,
            document.member_input("T-0001", "local_b")
        ),
        (true, 4)
    );
}

/// The board's All time is the days' sum, so an untied turn counts on its day.
#[test]
fn the_days_sum_to_the_tasks_and_the_untied_and_a_turn_after_midnight_utc_is_on_the_new_day()
 {
    let (company, ask) = company();
    let mut lines = vec![
        // A turn that names no task yet: untied, on its day all the same.
        Line::user("hello", "12:00").stamped("2026-11-01T22:00:00Z"),
        Line::assistant("a0", 2_000_000, vec![], "").stamped("2026-11-01T22:01:00Z"),
        Line::user("Start on T-0001", "12:00").stamped("2026-11-01T23:59:59Z"),
        Line::assistant("a1", 1_000_000, vec![], "").stamped("2026-11-02T00:00:30Z"),
        Line::user("Go on with T-0001", "12:00").stamped("2026-11-02T00:00:01Z"),
        Line::assistant("a2", 3_000_000, vec![], "").stamped("2026-11-02T00:01:00Z"),
    ];
    lines.extend(Line::send(
        "s1",
        "bin/co msg send lead-1 --body-file x",
        "sent M-0100 to lead-1: lead-1\n",
        "2026-11-02T00:02:00Z",
    ));
    company.transcript("ca").write(&lines);

    let document = company.answer(&ask);
    let usd = Tokens::counted(1_000_000, 0, 0, 0)
        .priced(&Prices::default(), MODEL, 0)
        .usd;
    assert_eq!(
        document.days,
        BTreeMap::from([
            ("2026-11-01".to_owned(), round4(3.0 * usd)),
            ("2026-11-02".to_owned(), round4(3.0 * usd)),
        ])
    );
    let days: f64 = document.days.values().sum();
    let counted: f64 = document
        .tasks
        .values()
        .map(|task| task.total.usd)
        .sum::<f64>()
        + document
            .untied
            .values()
            .map(|tokens| tokens.usd)
            .sum::<f64>();
    assert!((days - counted).abs() < 1e-6, "{days} against {counted}");
}

/// A launcher writes nanoseconds.
#[test]
fn a_stamp_in_nanoseconds_or_an_offset_falls_on_its_utc_day() {
    let day = |stamp: &str| stamp.parse::<Timestamp>().ok().map(UtcDay::utc_day);
    assert_eq!(
        day("2026-12-13T23:43:30.123456789Z"),
        Some(date(2026, 12, 13))
    );
    assert_eq!(day("2026-12-14T01:00:00+02:00"), Some(date(2026, 12, 13)));
    assert_eq!(day("not a time"), None);
}
