//! What the end of a row asks its owner about: the reviews and the red runs that took long, the dearest first.

use co_core::{
    At,
    Body,
    Decision,
    Event,
    PrSettled,
    PrState,
    Verdict,
};
use co_fixtures::{
    pr,
    tasks::pull,
};
use co_review::hindsight::{
    Met,
    RedRun,
    RunsOf,
    Work,
};
use co_store::task::Task;
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::fixture::approve;

const ONE: &str = pr!(21);
const TWO: &str = pr!(22);
/// The row's owner.
const OWNER: &str = "local_owner";

/// So many minutes after the row was taken.
fn minute(minutes: i64) -> Timestamp {
    Timestamp::UNIX_EPOCH + SignedDuration::from_mins(minutes)
}

/// `by`'s word on `url`, so many minutes after the take.
fn says(by: &str, url: &str, decision: Decision, minutes: i64) -> Event {
    let verdict = Verdict {
        decision,
        name: by.to_owned(),
        ..approve(url, "reviewer", &[])
    };
    Event {
        at: At::from(minute(minutes)),
        session: format!("local_{by}"),
        body: Body::from(verdict),
    }
}

/// `times` red runs of `command`, each of so many minutes.
fn red(command: &str, times: usize, minutes: i64) -> Vec<RedRun> {
    vec![
        RedRun {
            command: command.to_owned(),
            took: SignedDuration::from_mins(minutes),
        };
        times
    ]
}

/// What is told of a row that leaves [`ONE`] and ends 100 minutes after its take.
fn told(events: &[Event], red: &[RedRun]) -> Vec<String> {
    // Eve's second conversation joined under her session.
    let task = Task {
        events: events.iter().cloned().map(Into::into).collect(),
        aliases: [("local_eve-again".to_owned(), "local_eve".to_owned())].into(),
        ..Task::default()
    };
    let work = Work {
        task: &task,
        owner: OWNER,
        prs: &[pull(ONE)],
        red,
        now: minute(100),
    };
    work.met().iter().map(Met::to_string).collect()
}

/// Break: count from the reviewer's last no, and a round of three noes is as short as its last.
#[test]
fn a_round_counts_from_the_first_no_to_the_yes() {
    let rounds = [
        says("ada", ONE, Decision::Changes, 10),
        says("ada", ONE, Decision::Changes, 35),
        says("ada", ONE, Decision::Approve, 40),
    ];
    assert_eq!(
        told(&rounds, &[]),
        [format!("ada asked for changes on {ONE}: 30 min")]
    );
    let short = [
        says("ada", ONE, Decision::Changes, 10),
        says("ada", ONE, Decision::Approve, 39),
    ];
    assert!(told(&short, &[]).is_empty());
}

/// Breaks: count any reviewer's yes as the end, and a no that stands is not told; end a no that came after the settling
/// before it began; tell a member's conversations apart; or its positions not, and a yes in one ends a no in another.
#[test]
fn a_no_ends_with_the_yes_of_its_own_reviewer() {
    let events = [
        says("ada", ONE, Decision::Changes, 10),
        says("bob", ONE, Decision::Approve, 12),
    ];
    assert_eq!(
        told(&events, &[]),
        [format!("ada asked for changes on {ONE}: 90 min")]
    );

    let settled = Event {
        at: At::from(minute(15)),
        session: "co-watch".to_owned(),
        body: Body::from(PrSettled {
            url: pull(ONE).into(),
            state: PrState::Merged,
        }),
    };
    let late = [
        says("ada", ONE, Decision::Approve, 10),
        settled,
        says("ada", ONE, Decision::Changes, 30),
    ];
    assert_eq!(
        told(&late, &[]),
        [format!("ada took a yes on {ONE} back: 0 min")]
    );

    let joined = [
        says("eve", ONE, Decision::Changes, 10),
        says("eve-again", ONE, Decision::Approve, 12),
    ];
    assert!(told(&joined, &[]).is_empty());

    let mut other = says("ada", ONE, Decision::Approve, 12);
    if let Body::Verdict(verdict) = &mut other.body {
        verdict.role = "architect".into();
    }
    let seats = [says("ada", ONE, Decision::Changes, 10), other];
    assert_eq!(
        told(&seats, &[]),
        [format!("ada asked for changes on {ONE}: 90 min")]
    );
}

/// Break: take a run without a row in from the take on, and two rows held together both count it.
#[test]
fn a_run_that_names_no_row_is_of_the_first_row_that_ends_after_it() {
    let of = RunsOf {
        owner: "dev-row",
        task: "T-0001",
        row: "B",
        since: minute(10),
        rowless_since: minute(20),
    };
    assert!(of.takes_in(Some("B"), minute(10)) && of.takes_in(None, minute(20)));
    assert!(!of.takes_in(Some("A"), minute(30)) && !of.takes_in(None, minute(19)));
}

/// Break: take a no after a yes for a round, and a short one is not told.
#[test]
fn a_yes_taken_back_is_told_however_short_it_was() {
    let events = [
        says("ada", ONE, Decision::Approve, 10),
        says("ada", ONE, Decision::Changes, 20),
        says("ada", ONE, Decision::Approve, 25),
    ];
    assert_eq!(
        told(&events, &[]),
        [format!("ada took a yes on {ONE} back: 5 min")]
    );
}

/// Breaks: count the no as a yes taken back; or lose it, and a long round is not told.
#[test]
fn a_yes_replaced_within_two_minutes_was_not_taken_back() {
    let replaced = |until| {
        let events = [
            says("ada", ONE, Decision::Approve, 10),
            says("ada", ONE, Decision::Changes, 12),
            says("ada", ONE, Decision::Approve, until),
        ];
        told(&events, &[])
    };
    assert!(replaced(20).is_empty());
    assert_eq!(
        replaced(42),
        [format!("ada asked for changes on {ONE}: 30 min")]
    );
}

/// Break: count from the last yes, and one said twice at a commit is taken back unseen.
#[test]
fn a_yes_said_twice_stands_since_the_first() {
    let events = [
        says("ada", ONE, Decision::Approve, 10),
        says("ada", ONE, Decision::Approve, 70),
        says("ada", ONE, Decision::Changes, 71),
        says("ada", ONE, Decision::Approve, 75),
    ];
    assert_eq!(
        told(&events, &[]),
        [format!("ada took a yes on {ONE} back: 4 min")]
    );
}

/// Break: read every verdict of the task, and an owner is asked about another row's review, or its own.
#[test]
fn another_request_and_the_owner_s_own_word_are_not_asked_about() {
    let events = [
        says("ada", TWO, Decision::Changes, 10),
        says("owner", ONE, Decision::Changes, 10),
    ];
    assert!(told(&events, &[]).is_empty());
}

/// Break: count the runs of all commands together, and five different red tests read as one that failed five times.
#[test]
fn a_command_is_told_at_its_fifth_red_run() {
    assert!(
        told(
            &[],
            &[red("cargo test", 4, 1), red("cargo clippy", 4, 1)].concat()
        )
        .is_empty()
    );
    let runs = red("cargo test", 5, 1);
    assert_eq!(told(&[], &runs), ["`cargo test` ended red 5 times: 5 min"]);
}

/// Break: leave out the sort, and the dearest stands last.
#[test]
fn the_dearest_stands_first() {
    let events = [
        says("ada", ONE, Decision::Changes, 10),
        says("ada", ONE, Decision::Approve, 50),
    ];
    let runs = red("cargo test", 3, 20);
    assert_eq!(
        told(&events, &runs),
        [
            "3 runs ended red: 60 min".to_owned(),
            format!("ada asked for changes on {ONE}: 40 min"),
        ]
    );
}
