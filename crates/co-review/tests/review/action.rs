//! What the conversation of a member was given, as the staff log holds it.

use co_core::{
    ActionSummed,
    PrLinked,
    TEAM_LEAD,
};
use co_fixtures::tasks::{
    URL,
    pull,
};
use co_review::summary::SummaryOf;
use co_store::{
    action::Action,
    roster::Roster,
};

use crate::{
    fixture::{
        Desk,
        Outcome,
    },
    hands::Case,
};

/// The request that the task links.
fn linked() -> PrLinked {
    PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    }
}

/// Breaks: write a line for each repeated take; leave out of a line what the conversation knew before; carry it over to
/// another conversation; or write what a team lead is given, who keeps one conversation for all.
#[test]
fn a_line_names_all_that_a_conversation_was_given() -> Outcome {
    let desk = Desk::open()?;
    for (key, role) in [("dev-row", "developer"), (TEAM_LEAD, TEAM_LEAD)] {
        desk.hire(key, role, "claude")?;
    }
    let [menu, bell]: [Action; 2] = [
        "developer/work/T-0001/Menu".parse()?,
        "developer/review/acme/shop#7".parse()?,
    ];
    let lines = || -> Outcome<usize> {
        let log = desk.store().read_log("staff")?;
        let holds = |line: &&str| line.contains(r#""holds""#);
        Ok(log.lines().filter(holds).count())
    };
    let known = |conversation: &str| -> Outcome<Vec<Action>> {
        let roster = Roster::of(desk.store())?;
        Ok(roster.known_to("local_dev-row", conversation).to_vec())
    };
    desk.co(TEAM_LEAD).given_to("c-9", [menu.clone()])?;
    assert_eq!(lines()?, 0);
    let co = desk.co("dev-row");
    co.given_to("c-1", [menu.clone()])?;
    co.given_to("c-1", [menu.clone(), bell.clone(), bell.clone()])?;
    co.given_to("c-1", [bell.clone()])?;
    assert_eq!(lines()?, 2);
    assert_eq!(known("c-1")?, [menu, bell.clone()]);
    co.given_to("c-2", [bell.clone()])?;
    assert_eq!(lines()?, 3);
    assert_eq!(known("c-2")?, [bell]);
    Ok(())
}

/// Breaks: let anybody write how far a review is; let whoever had it before write over the words of who has it now; keep it
/// under the row's name; or let the daemon take a line that the command refuses.
#[test]
fn who_was_given_an_action_last_says_how_far_it_is() -> Outcome {
    let desk = Desk::open()?;
    for key in ["dev-one", "dev-two"] {
        desk.hire(key, "developer", "claude")?;
    }
    desk.write_as("developer", linked())?;
    let review: Action = "developer/review/acme/shop#9".parse()?;
    let read = || SummaryOf::of_action(desk.store().reading(), &review);
    assert!(desk.co("dev-one").sum_up_action(&review, "Mine.").is_err());
    desk.co("dev-one").given_to("c-1", [review.clone()])?;
    assert_eq!(read()?, None);
    desk.co("dev-one")
        .sum_up_action(&review, "The door is read.")?;
    let told = read()?.ok_or("a summary")?.to_string();
    assert!(told.starts_with(&format!("{review}, ")), "{told}");
    assert!(told.ends_with(":\nThe door is read."), "{told}");
    desk.co("dev-two").given_to("c-2", [review.clone()])?;
    assert!(desk.co("dev-one").sum_up_action(&review, "Again.").is_err());
    desk.co("dev-two").sum_up_action(&review, "The lock too.")?;

    let case = Case::of(desk)?;
    let summed = |action: &str| ActionSummed {
        action: action.to_owned(),
        text: "All of it.".to_owned(),
    };
    for (key, action, may) in [
        ("dev-two", review.to_string(), true),
        ("dev-one", review.to_string(), false),
        ("dev-two", "developer/review/acme/shop#8".to_owned(), false),
        ("dev-two", "no key".to_owned(), false),
    ] {
        let line = case.event(key, summed(&action))?;
        let handed = case.adds(key, &case.log(), &line)?;
        assert_eq!(handed.is_ok(), may, "{key} {action}: {handed:?}");
    }
    Ok(())
}
