//! How long a task was in progress, per step.

use co_store::{
    board::{
        Listed,
        ListedStep,
    },
    task::Step,
};
use co_usage::{
    Ask,
    document::{
        Active,
        StepTime,
    },
};
use jiff::Timestamp;

use crate::fixture::listed;

/// `hh:mm` on 2026-11-01.
fn at(hhmm: &str) -> Timestamp {
    format!("2026-11-01T{hhmm}:00Z")
        .parse()
        .unwrap_or_else(|e| panic!("{hhmm}: {e}"))
}

fn steps(entered: &[(Step, &str)]) -> Vec<ListedStep> {
    entered
        .iter()
        .map(|(step, hhmm)| ListedStep {
            step: *step,
            at: at(hhmm).into(),
            note: String::new(),
        })
        .collect()
}

fn active(seconds: i64, steps: &[(Step, i64)]) -> Active {
    Active {
        seconds,
        steps: steps
            .iter()
            .map(|(step, seconds)| StepTime {
                step: *step,
                seconds: *seconds,
            })
            .collect(),
    }
}

#[test]
fn work_at_once_counts_once_and_splits_by_step_until_done() {
    let spans = [
        (at("10:10"), at("10:20")),
        (at("10:25"), at("10:40")),
        (at("10:35"), at("10:50")),
        (at("11:50"), at("12:30")),
    ];
    let entered = steps(&[
        (Step::Intake, "10:00"),
        (Step::Execution, "10:30"),
        (Step::Done, "12:00"),
    ]);
    assert_eq!(
        Active::of(&spans, &entered, at("13:00")),
        active(
            45 * 60,
            &[(Step::Intake, 15 * 60), (Step::Execution, 30 * 60)]
        )
    );
}

#[test]
fn a_step_entered_twice_sums_and_the_last_runs_until_now() {
    let entered = steps(&[
        (Step::Intake, "10:00"),
        (Step::Execution, "10:30"),
        (Step::Triage, "11:00"),
        (Step::Execution, "11:30"),
    ]);
    assert_eq!(
        Active::of(&[(at("10:40"), at("11:40"))], &entered, at("12:00")),
        active(
            60 * 60,
            &[
                (Step::Intake, 0),
                (Step::Execution, 30 * 60),
                (Step::Triage, 30 * 60)
            ]
        )
    );
}

#[test]
fn an_ask_naming_no_step_is_refused() -> Result<(), serde_json::Error> {
    // Read as text, a step co-store renamed would count as no step, without an error.
    let ask = Ask {
        tasks: vec![Listed {
            steps: steps(&[(Step::Intake, "10:00")]),
            ..listed("T-0001")
        }],
        staff: None,
        since: None,
    };
    let renamed = serde_json::to_string(&ask)?.replace("\"intake\"", "\"intook\"");
    assert!(serde_json::from_str::<Ask>(&renamed).is_err());
    Ok(())
}
