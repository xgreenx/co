//! The known issues that merged requests left, and what their reviews found by weeks.

use co_core::{
    Became,
    Decision,
    Judged,
    Mend,
    Raised,
    ReviewRound,
    Severity,
    Tags,
    Verdict,
    Worked,
};
use co_fixtures::{
    pr,
    tasks::pull,
};
use co_review::known::{
    Asked,
    LeftThere,
    Mended,
    RoundSum,
};
use co_store::task::{
    Step,
    Tasks as _,
};
use jiff::Timestamp;

use crate::{
    fixture::{
        Desk,
        LATER,
        Outcome,
        approve,
    },
    leftover::{
        ONE,
        desk,
        finding,
    },
};

/// A small finding at `place` that its reviewer sorted as `mend`.
fn sorted(mend: Mend, place: &str) -> Tags {
    Tags {
        mend: Some(mend),
        ..finding(Severity::Low, place)
    }
}

/// Breaks: list what waits for a row among the known issues, or not at all; list a finding of a request that is open, or one to
/// be mended now; go by the day of the verdict; or leave out where one stands.
#[test]
fn the_known_issues_are_told_apart_from_what_waits_for_a_row() -> Outcome {
    let desk = desk("")?;
    let left = vec![
        sorted(Mend::Leave, "src/gate.rs:3"),
        sorted(Mend::Later, "src/lock.rs:9"),
        sorted(Mend::Now, "src/wall.rs:1"),
    ];
    let open = Verdict {
        findings: left.clone(),
        ..approve(pr!(30), "developer", &[])
    };
    desk.merges_with(ONE, left)?;
    desk.write_as("peer", open)?;
    let co = desk.co("manager");
    let known = co.known_issues(Asked::default())?;
    let places = |part: Vec<&LeftThere>| -> Vec<String> {
        part.into_iter().map(|one| one.place.clone()).collect()
    };
    assert_eq!(
        places(known.issues.values().flatten().collect()),
        ["src/gate.rs:3"]
    );
    assert_eq!(
        places(known.waiting.values().flatten().collect()),
        ["src/lock.rs:9"]
    );
    let told = known.to_string();
    let sha = approve(ONE, "developer", &[]).sha.ok_or("a commit")?;
    let line = format!("{ONE} at {sha}, found by dry-peer, merged 2026-12-17");
    assert_eq!(told.matches(&line).count(), 2, "{told}");
    assert!(
        told.find("Known issues") < told.find("src/gate.rs:3")
            && told.find("Waiting for a row") > told.find("src/gate.rs:3"),
        "{told}"
    );

    let after = Asked {
        since: Some("2026-12-18".parse()?),
        ..Asked::default()
    };
    assert!(co.known_issues(after)?.issues.is_empty());
    let other = "acme/other".parse()?;
    let elsewhere = Asked {
        repo: Some(&other),
        ..Asked::default()
    };
    assert!(co.known_issues(elsewhere)?.issues.is_empty());
    Ok(())
}

/// Breaks: list a place once for each of its reviewers; or leave out what one of them says.
#[test]
fn a_place_is_listed_once_with_all_that_its_reviewers_say() -> Outcome {
    let desk = desk("")?;
    let says = |text: &str| Tags {
        text: text.to_owned(),
        ..sorted(Mend::Leave, "src/gate.rs:3")
    };
    let lead = Verdict {
        findings: vec![says("Nobody locks it.")],
        ..approve(ONE, "team-lead", &[])
    };
    desk.write_as("team-lead", lead)?;
    desk.merges_with(ONE, vec![says("It opens.")])?;
    let told = desk
        .co("manager")
        .known_issues(Asked::default())?
        .to_string();
    let sha = approve(ONE, "team-lead", &[]).sha.ok_or("a commit")?;
    let place = format!(
        "- `src/gate.rs:3`, found 2 times:\n  - dry-team-lead at {sha}: Nobody locks it.\n  - dry-peer at {sha}: It opens.\n  \
         {ONE}, merged 2026-12-17\n"
    );
    assert!(told.contains(&place), "{told}");
    assert!(
        told.starts_with("Known issues, which stay as they are: 1\n"),
        "{told}"
    );
    Ok(())
}

/// Break: say of a finding that it waits for a row, while its task is closed and no other gathers any.
#[test]
fn what_no_row_can_take_does_not_wait_for_one() -> Outcome {
    let desk = desk("")?;
    desk.merges_with(ONE, vec![sorted(Mend::Later, "src/lock.rs:9")])?;
    let waits = |desk: &Desk| -> Outcome<usize> {
        let known = desk.co("manager").known_issues(Asked::default())?;
        Ok(known.waiting.values().map(Vec::len).sum())
    };
    assert_eq!(waits(&desk)?, 1);
    desk.co("manager")
        .step(&desk.task, Step::Done, "stopped: a trial")?;
    assert_eq!(waits(&desk)?, 0);
    Ok(())
}

/// Breaks: count a finding that a later review withdrew as mended, or one whose row is open; count a request once for each of its
/// reviews; or add up the rounds of different numbers.
#[test]
fn a_week_counts_what_was_found_and_what_is_mended() -> Outcome {
    let mut desk = desk("")?;
    let found = |mend| sorted(mend, "src/gate.rs:3");
    let round = |found, steps| ReviewRound {
        found,
        withdrawn: 0,
        minutes: 4,
        worked: Some(Worked {
            steps,
            code: 1,
            searched: 0,
        }),
    };
    let asks = Verdict {
        decision: Decision::Changes,
        findings: vec![found(Mend::Now), found(Mend::Now)],
        rounds: vec![round(2, 10), round(0, 3)],
        ..approve(ONE, "developer", &[])
    };
    desk.write_as("peer", asks)?;
    let task = desk.store().load(&desk.task)?;
    let given = task.verdicts().next_back().ok_or("a verdict")?;
    let judged = |finding, became| Judged {
        raised: Raised {
            by: task.member_id(given.session).to_owned(),
            at: given.at,
            finding,
        },
        became,
    };
    // A finding is known by the moment of its verdict.
    let an_hour_later: Timestamp = LATER.parse()?;
    desk.go_to(an_hour_later);
    let ends = Verdict {
        judged: vec![
            judged(1, Became::Fixed),
            judged(2, Became::Withdrawn("no".to_owned())),
        ],
        findings: vec![found(Mend::Later), found(Mend::Leave)],
        ..approve(ONE, "developer", &[])
    };
    desk.write_as("peer", ends)?;
    desk.merges_with(ONE, Vec::new())?;
    let weeks = desk.co("manager").reviewed_by_weeks(Asked::default())?;
    let [(monday, week)] = &Vec::from_iter(&weeks.weeks)[..] else {
        return Err(format!("{weeks:?}").into());
    };
    assert_eq!(monday.to_string(), "2026-12-14");
    let counted = |found, mended| Mended { found, mended };
    assert_eq!(
        (
            week.requests,
            week.sent_back,
            week.now,
            week.later,
            week.leave
        ),
        (1, 1, counted(2, 1), counted(1, 0), 1)
    );
    let one = RoundSum {
        reviews: 1,
        minutes: 4,
        worked: 1,
        code: 1,
        ..RoundSum::default()
    };
    let first = RoundSum {
        found: 2,
        steps: 10,
        ..one
    };
    assert_eq!(weeks.rounds, [first, RoundSum { steps: 3, ..one }]);
    let told = weeks.to_string();
    assert!(
        told.contains("| 2026-12-14 | 1 | 1.0 | 2 | 1 | 1 | 0 | 1 |"),
        "{told}"
    );

    let rows = desk.at_once("manager", None)?;
    assert_eq!(rows, [format!("{}/Later1", desk.task)]);
    let mended = |desk: &Desk| -> Outcome<usize> {
        let weeks = desk.co("manager").reviewed_by_weeks(Asked::default())?;
        Ok(weeks.weeks.values().map(|week| week.later.mended).sum())
    };
    assert_eq!(mended(&desk)?, 0, "its row is open");
    desk.row_done("Later1")?;
    assert_eq!(mended(&desk)?, 1);
    assert!(desk.store().load(&desk.task)?.merged(&pull(ONE)));
    Ok(())
}
