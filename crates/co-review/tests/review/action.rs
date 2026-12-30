//! What the conversation of a member was given, as the staff log holds it.

use co_core::{
    At,
    TEAM_LEAD,
};
use co_fixtures::tasks::AT;
use co_store::{
    action::Action,
    roster::{
        Began,
        Change,
        Holds,
        Roster,
    },
};

use crate::fixture::{
    Desk,
    Outcome,
};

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

/// Break: keep the daemon's word that it began a conversation for one action once that was given another.
#[test]
fn another_action_ends_the_word_that_a_conversation_was_begun_for_one() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-row", "developer", "claude")?;
    let own = "local_dev-row";
    let [review, menu]: [Action; 2] = [
        "developer/review/acme/shop#7".parse()?,
        "developer/work/T-0001/Menu".parse()?,
    ];
    let at = AT.parse::<At>()?;
    desk.staff(Change::Began(Began {
        at,
        session: own.to_owned(),
        conversation: "c-1".to_owned(),
        empty: true,
    }))?;
    desk.staff(Change::Holds(Holds {
        at,
        session: own.to_owned(),
        conversation: "c-1".to_owned(),
        actions: vec![review.clone()],
        begun: true,
    }))?;
    let begun = || -> Outcome<Option<Action>> {
        Ok(Roster::of(desk.store())?.begun_for(own).cloned())
    };
    let co = desk.co("dev-row");
    co.given_to("c-1", [review.clone()])?;
    assert_eq!(begun()?, Some(review), "its take says nothing new");
    co.given_to("c-1", [menu])?;
    assert_eq!(begun()?, None);
    Ok(())
}
