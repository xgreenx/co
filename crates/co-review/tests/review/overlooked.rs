//! What a member's own reviews missed: when it is asked about it, and what lets its next verdict through.

use std::slice;

use co_core::{
    Body,
    Decision,
    Fix,
    MetSaid,
    PrLinked,
    Tags,
    Trigger,
    Verdict,
    VerdictAct,
};
use co_fixtures::{
    pr,
    tasks::pull,
};
use co_ledger::gripes::Gripes;
use co_review::finish::MetAnswer;
use co_store::task::Tasks as _;

use crate::fixture::{
    Desk,
    Outcome,
    Refused,
    approve,
};

const ONE: &str = pr!(21);

/// `name`'s no on [`ONE`] in `role`, with one finding that `trigger` reaches.
fn no(name: &str, role: &str, trigger: Trigger) -> Verdict {
    Verdict {
        decision: Decision::Changes,
        name: name.to_owned(),
        findings: vec![Tags {
            place: "src/a.rs:12".into(),
            severity: None,
            mend: None,
            goes_out: None,
            trigger,
            fix: Fix::Small,
            rule: "none".into(),
            text: "The door\nstays open.".into(),
        }],
        ..approve(ONE, role, &[])
    }
}

/// A desk where the member `peer` said yes to [`ONE`] as a developer, and `ada` then found something there.
fn overlooked() -> Outcome<Desk> {
    let desk = Desk::open()?;
    let url = pull(ONE);
    desk.write_as(
        "dev-row",
        PrLinked {
            url: url.into(),
            author: String::new(),
        },
    )?;
    desk.write_as("peer", approve(ONE, "developer", &[]))?;
    desk.write_as("ada", no("ada", "developer", Trigger::Realistic))?;
    Ok(desk)
}

/// Breaks: let the next verdict through without a word; ask again after the answer, or twice at once; refuse the same command sent twice;
/// forget to store what was said.
#[test]
fn a_member_says_what_keeps_its_next_review_from_what_the_last_one_missed() -> Outcome {
    let desk = overlooked()?;
    desk.write_as("ada", no("ada", "developer", Trigger::Realistic))?;
    let what =
        format!("you said yes to {ONE}, and ada found there: The door stays open.");
    let told = desk.co("peer").overlooked()?.to_string();
    assert!(told.contains(&format!("\n1. {what}\n")), "{told}");
    assert!(
        !told.contains("\n2. "),
        "the same finding twice is one: {told}"
    );
    assert!(
        told.ends_with("co verdict … --met \"1=<N-…, fault what, or once why>\"\n"),
        "{told}"
    );
    let refused = desk.co("peer").judge_reviews(desk.id(), &[]).refused();
    assert!(refused.contains(&what), "{refused}");

    let fault: MetAnswer = "1=fault no list names the doors to look at".parse()?;
    desk.co("peer")
        .judge_reviews(desk.id(), slice::from_ref(&fault))?;
    desk.co("peer")
        .judge_reviews(desk.id(), slice::from_ref(&fault))?;
    assert_eq!(desk.co("peer").overlooked()?.to_string(), "");
    let task = desk.store().load(desk.id().as_str())?;
    let mut judged = task.events.iter().filter_map(|event| match &event.body {
        Body::ReviewsJudged(judged) => Some(&judged.met),
        _ => None,
    });
    let met = judged.next().ok_or("nothing is stored")?;
    let gripes = Gripes::of(desk.store())?;
    let gripe = gripes.by_cost().into_iter().next().ok_or("no gripe")?;
    assert_eq!(
        (met[0].what.as_str(), &met[0].said),
        (what.as_str(), &MetSaid::Fault(gripe.id))
    );
    assert!(judged.next().is_none());
    Ok(())
}

/// Break: read the answers of no closed task, and one given with a verdict there is asked for again.
#[test]
fn an_answer_with_a_verdict_on_a_closed_task_counts() -> Outcome {
    let desk = overlooked()?;
    let desk = desk.later();
    desk.write_as("peer", approve(pr!(22), "developer", &[]))?;
    let mut closed = desk.open_task("Another")?;
    while closed != "T-0008" {
        closed = desk.open_task("Another")?;
    }
    desk.co("peer")
        .judge_reviews(&closed.parse()?, &["1=once the door was new".parse()?])?;
    assert_eq!(desk.co("peer").overlooked()?.to_string(), "");
    desk.co("peer").judge_reviews(desk.id(), &[])?;
    Ok(())
}

/// Break: refuse a verdict for what showed after the member's last one, which it has not read yet.
#[test]
fn a_verdict_is_not_held_for_what_its_member_has_not_read() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as("peer", approve(ONE, "developer", &[]))?;
    let desk = desk.later();
    desk.write_as("ada", no("ada", "developer", Trigger::Realistic))?;
    desk.co("peer").judge_reviews(desk.id(), &[])?;
    assert!(!desk.co("peer").overlooked()?.to_string().is_empty());
    desk.write_as("peer", approve(pr!(22), "developer", &[]))?;
    desk.co("peer").judge_reviews(desk.id(), &[]).refused();
    Ok(())
}

/// Breaks: ask about what another role looks for, a crafted case, a newer commit, the member's own request, or a yes that
/// it never gave; leave out the review that an author gave apart from its work or before the change was
/// its own, or a yes that it took back itself.
#[test]
fn only_a_real_miss_of_the_same_seat_at_the_same_commit_is_asked_about() -> Outcome {
    let newer = Verdict {
        sha: Some("b".repeat(40).parse()?),
        ..no("ada", "developer", Trigger::Realistic)
    };
    for not in [
        no("ada", "architect", Trigger::Realistic),
        no("ada", "developer", Trigger::Crafted),
        newer,
    ] {
        let desk = Desk::open()?;
        desk.write_as("peer", approve(ONE, "developer", &[]))?;
        desk.write_as("ada", not)?;
        assert_eq!(desk.co("peer").overlooked()?.to_string(), "");
    }
    let desk = overlooked()?;
    desk.write_as("dev-row", approve(ONE, "developer", &[]))?;
    desk.write_as("bob", no("bob", "developer", Trigger::Realistic))?;
    assert_eq!(desk.co("dev-row").overlooked()?.to_string(), "");
    assert_eq!(desk.co("bob").overlooked()?.to_string(), "");

    // The author's yes in its review apart from the work is one like any other's.
    let apart = Verdict {
        act: Some(VerdictAct::Review),
        ..approve(ONE, "developer", &[])
    };
    desk.write_as("dev-row", apart)?;
    desk.write_as(
        "dev-row",
        Verdict {
            act: Some(VerdictAct::Work),
            ..approve(ONE, "developer", &[])
        },
    )?;
    desk.write_as("eve", no("eve", "developer", Trigger::Realistic))?;
    let told = desk.co("dev-row").overlooked()?.to_string();
    assert!(told.contains("and eve found there"), "{told}");

    // A yes that a peer gave stays a review once the request is theirs.
    let desk = overlooked()?;
    let link = PrLinked {
        url: pull(ONE).into(),
        author: String::new(),
    };
    desk.write_as("peer", link)?;
    let told = desk.co("peer").overlooked()?.to_string();
    assert!(told.contains("and ada found there"), "{told}");

    let desk = Desk::open()?;
    desk.write_as("peer", approve(ONE, "developer", &[]))?;
    let desk = desk.later();
    desk.write_as("peer", no("peer", "developer", Trigger::Crafted))?;
    let told = desk.co("peer").overlooked()?.to_string();
    assert!(
        told.contains(&format!("1. you took your yes on {ONE} back")),
        "{told}"
    );
    Ok(())
}

/// Break: count any yes that its reviewer takes back, and one mended by the thread printed after it is a miss.
#[test]
fn a_yes_that_its_reviewer_replaces_at_once_is_no_miss() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as("peer", approve(ONE, "developer", &[]))?;
    desk.write_as("peer", no("peer", "developer", Trigger::Realistic))?;
    assert_eq!(desk.co("peer").overlooked()?.to_string(), "");
    desk.co("peer").judge_reviews(desk.id(), &[])?;
    Ok(())
}

/// Break: count from the last yes, and one that stood for an hour and was said again is taken back unseen.
#[test]
fn a_yes_said_twice_is_taken_back_since_the_first() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as("peer", approve(ONE, "developer", &[]))?;
    let desk = desk.later();
    desk.write_as("peer", approve(ONE, "developer", &[]))?;
    desk.write_as("peer", no("peer", "developer", Trigger::Realistic))?;
    let told = desk.co("peer").overlooked()?.to_string();
    assert!(told.contains("1. you took your yes on"), "{told}");
    Ok(())
}
