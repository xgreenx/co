//! What a member's `co agent` jobs spent, from the log each job adds its line to.

use std::{
    collections::BTreeMap,
    fs,
    thread,
};

use co_usage::tokens::round4;
use jiff::Timestamp;

use crate::fixture::{
    Company,
    Line,
    Log,
    co,
    job,
};

/// local_d's own turn on its task, 5,000 input tokens on 2026-11-01.
fn company() -> Company {
    let company = Company::new();
    company.transcript("cd").write(&[
        Line::user("Work on T-0001", "12:00"),
        Line::assistant("d1", 5000, vec![], "12:01"),
    ]);
    company
}

#[test]
fn a_members_jobs_count_apart_from_its_own_session_and_on_the_day_each_ended() {
    let company = company();
    let without = company.answer(&co());
    company.ran("local_d", &job("2026-11-01T23:59:59Z", 700, 0.02));
    company.ran("local_d", &job("2026-11-02T00:00:01Z", 80, 0.01));
    company.ran("local_s", &job("2026-11-02T10:00:00Z", 9, 0.005));

    let document = company.answer(&co());

    assert_eq!(
        (document.jobs["local_d"].input, document.jobs["local_d"].usd),
        (780, 0.03)
    );
    assert_eq!(
        (document.jobs["local_s"].input, document.jobs["local_s"].usd),
        (9, 0.005)
    );
    assert_eq!(
        (&document.tasks, &document.untied),
        (&without.tasks, &without.untied)
    );
    assert_eq!(
        document.days,
        BTreeMap::from([
            (
                "2026-11-01".to_owned(),
                round4(without.days["2026-11-01"] + 0.02)
            ),
            ("2026-11-02".to_owned(), 0.015),
        ])
    );
}

#[test]
fn a_member_co_filed_under_its_claude_id_too_has_the_jobs_of_both() {
    // `co()` files the developer as local_d and as cd, which its transcript ties together.
    let company = company();
    company.running("cd", "local_d", None);
    company.ran("local_d", &job("2026-11-01T12:00:00Z", 700, 0.02));
    company.ran("cd", &job("2026-11-01T12:01:00Z", 80, 0.01));

    let document = company.answer(&co());

    assert_eq!(document.merged["cd"], "local_d");
    assert_eq!(document.jobs.keys().collect::<Vec<_>>(), ["local_d"]);
    assert_eq!(
        (document.jobs["local_d"].input, document.jobs["local_d"].usd),
        (780, 0.03)
    );
}

#[test]
fn a_job_run_under_a_members_claude_id_counts_for_the_member() {
    // A wake runs a member's conversation outside the app, so its jobs are filed under the Claude id `co` never lists.
    let company = company();
    company.running("cs", "local_s", None);
    company.ran("cs", &job("2026-11-01T12:00:00Z", 700, 0.02));

    assert_eq!(company.answer(&co()).jobs["local_s"].input, 700);
}

#[test]
fn a_job_of_no_member_counts_for_nobody() {
    let company = company();
    let without = company.answer(&co());
    company.ran("local_gone", &job("2026-11-01T12:00:00Z", 700, 0.02));

    assert_eq!(company.answer(&co()), without);
}

#[test]
fn a_running_tally_counts_a_job_as_it_ends_and_a_restarted_one_keeps_it() {
    let company = company();
    company.ran("local_d", &job("2026-11-01T12:00:00Z", 700, 0.02));
    let tally = company.tally();
    tally.first_pass();
    assert_eq!(
        tally.answer(&co(), Timestamp::UNIX_EPOCH).jobs["local_d"].input,
        700
    );

    company.ran("local_d", &job("2026-11-01T12:05:00Z", 80, 0.01));
    let after = tally.answer(&co(), Timestamp::UNIX_EPOCH);
    assert_eq!(after.jobs["local_d"].input, 780);

    let restarted = company.tally();
    restarted.first_pass();
    assert_eq!(restarted.opened(), 0);
    assert_eq!(restarted.answer(&co(), Timestamp::UNIX_EPOCH), after);
}

#[test]
fn a_line_that_is_no_job_counts_nothing_and_the_next_job_does() {
    let company = company();
    company.ran("local_d", &job("2026-11-01T12:00:00Z", 700, 0.02));
    Log(company.places().jobs.log("local_d")).append_bytes(b"[]\n{\"at\": \"today\"}\n");
    company.ran("local_d", &job("2026-11-01T12:05:00Z", 80, 0.01));

    assert_eq!(company.answer(&co()).jobs["local_d"].input, 780);
}

/// Breaks: read the new folder alone; or add to the old one.
#[test]
fn jobs_of_an_older_version_count_where_they_lie() {
    let company = company();
    let jobs = company.places().jobs;
    let [before, _] = jobs.logs("local_d");
    Log(before.clone()).write(&[job("2026-11-01T12:00:00Z", 700, 0.02)]);
    let held = fs::read(&before).expect("the old log");
    company.ran("local_d", &job("2026-11-01T12:05:00Z", 80, 0.01));

    assert_eq!(company.answer(&co()).jobs["local_d"].input, 780);
    assert_eq!(fs::read(&before).expect("the old log"), held);
}

#[test]
fn jobs_that_end_at_once_each_keep_their_line() {
    let company = company();
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..50 {
                    company.ran("local_d", &job("2026-11-01T12:00:00Z", 1, 0.0));
                }
            });
        }
    });

    assert_eq!(company.answer(&co()).jobs["local_d"].input, 400);
}
