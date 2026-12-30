//! What joining spares, by the log of a task.

use co_core::{
    PrRow,
    PrRowLeft,
    PrSettled,
    PrState,
    PullRequestRef,
    TakeSaid,
    Taken,
};
use co_fixtures::{
    pr,
    tasks::{
        URL,
        linked,
        numbered,
        pull,
        step,
    },
};
use co_review::joined::{
    Joined,
    Spared,
};
use co_store::task::{
    Step,
    Tasks as _,
};

use crate::fixture::{
    Desk,
    Outcome,
    approve,
};

const JOINED: &str = pr!(21);
const MERGED: &str = pr!(22);
const LINKED: &str = pr!(23);

/// B had an earlier request, which merged, and C one that others reviewed before it was joined. Breaks, each in turn: count
/// a request's first row; count a row that left; spare the reviews of C; let the merged request keep B from sparing any;
/// count the author's own review; count C's request once more as one that carries; count a row that came with the link, one
/// that the link took, also where the request shows a change opened before it, or one of them that left and came back; or count what was joined before `since`.
#[test]
fn a_joined_piece_spares_the_reviews_and_the_run_of_a_request_of_its_own() -> Outcome {
    let desk = Desk::open()?;
    let of = |url: &str, rows: &[&str]| {
        let (row, beside) = rows.split_last().expect("a row");
        PrRow {
            url: pull(url).into(),
            row: (*row).to_owned(),
            beside: beside.iter().map(|row| (*row).to_owned()).collect(),
        }
    };
    let ends = |url: &str, state| PrSettled {
        url: pull(url).into(),
        state,
    };
    for url in [JOINED, MERGED] {
        desk.write_as("developer", linked(url))?;
        desk.write_as("peer", approve(url, "developer", &[]))?;
    }
    desk.write_as("developer", of(MERGED, &["B"]))?;
    desk.write_as("developer", ends(MERGED, PrState::Merged))?;
    desk.write_as("developer", of(JOINED, &["C", "E"]))?;
    for rows in [
        &["A"][..],
        &["A", "B"],
        &["A", "B", "D"],
        &["A", "B", "D", "C"],
    ] {
        desk.write_as("developer", of(URL, rows))?;
    }
    desk.write_as("developer", ends(JOINED, PrState::Closed))?;
    for body in numbered(LINKED) {
        desk.write_as("developer", body)?;
    }
    for rows in [&["X"][..], &["X", "Y"]] {
        let taken = Taken {
            role: "developer".to_owned(),
            member: "local_developer".to_owned(),
            name: "dry-developer".to_owned(),
            row: rows.concat(),
            repos: Vec::new(),
            word: None,
            goes_on: false,
            leaves: None,
            said: TakeSaid::default(),
        };
        desk.write_as("developer", taken)?;
        desk.write_as("developer", step(Step::Execution, ""))?;
        desk.write_as("developer", of(LINKED, rows))?;
    }
    desk.write_as("developer", approve(LINKED, "developer", &[]))?;
    for rows in [&["X"][..], &["X", "Y"]] {
        desk.write_as("developer", of(LINKED, rows))?;
    }
    let left = PrRowLeft {
        url: pull(URL).into(),
        row: "D".to_owned(),
    };
    desk.write_as("developer", left)?;
    desk.write_as("developer", approve(URL, "developer", &[]))?;
    let desk = desk.approved(URL)?;

    let tasks = desk.store().tasks()?.tasks;
    let joined = Joined::of(&tasks, "2020-01-01T00:00:00+00:00".parse()?);
    let into: PullRequestRef = pull(URL);
    let spared = Spared {
        requests: 1,
        pieces: 2,
        reviews: 2,
        runs: 1,
    };
    assert_eq!(joined, Joined([(into.repo.clone(), spared)].into()));
    assert_eq!(
        joined.to_string(),
        format!(
            "{}: 1 request carried 2 joined pieces, which spared 2 reviews and 1 run of ci\n",
            into.repo
        )
    );
    assert_eq!(
        Joined::of(&tasks, "2100-01-01T00:00:00+00:00".parse()?).to_string(),
        ""
    );
    Ok(())
}
