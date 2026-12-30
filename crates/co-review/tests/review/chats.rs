//! What the chat of each member holds, and what that waits for.

use co_core::{
    Decision,
    PrLinked,
    Verdict,
};
use co_fixtures::tasks::{
    URL,
    pull,
};
use co_store::{
    Next,
    action::Action,
    roster::Roster,
};

use crate::fixture::{
    Desk,
    Outcome,
    approve,
};

impl Desk {
    /// The action of dev-row's chat with what it waits for; none where that holds nothing.
    fn chat(&self) -> Outcome<Option<(String, Option<String>)>> {
        let roster = Roster::of(self.store())?;
        let mut chats = self.co("manager").chats(&roster)?;
        let chat = chats.remove("local_dev-row");
        Ok(chat.map(|chat| (chat.action.act.short(), chat.waits)))
    }

    fn work(&self, row: &str) -> Outcome<Action> {
        Ok(format!("developer/work/{}/{row}", self.id()).parse()?)
    }
}

/// The name of a chat's action with what it waits for.
fn told(action: &str, waits: Option<&str>) -> Option<(String, Option<String>)> {
    Some((action.to_owned(), waits.map(str::to_owned)))
}

/// Breaks: name the first action that the conversation was given; go on naming a row that is done; name what an earlier
/// conversation of the chat was given; or leave out what the row waits for.
#[test]
fn a_chat_holds_the_last_action_that_is_not_over() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-row", "developer", "claude")?;
    let plan = |b: &str| {
        desk.plan(&[("A", "dev-row", "any", "open"), ("B", "dev-row", "any", b)])
    };
    plan("open")?;
    assert_eq!(desk.chat()?, None);
    desk.co("dev-row").given_to("c-1", [desk.work("A")?])?;
    assert_eq!(desk.chat()?, told("A", None));
    let desk = desk.later();
    desk.co("dev-row").given_to("c-1", [desk.work("B")?])?;
    desk.stand(&["B"], &Next::Approve(Vec::new()))?;
    assert_eq!(desk.chat()?, told("B", Some("its review")));
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row", "any", "done"),
    ])?;
    assert_eq!(desk.chat()?, told("A", None));
    desk.begins("dev-row", "c-2", "2026-12-17T12:00:00+00:00", true)?;
    assert_eq!(desk.chat()?, None);
    Ok(())
}

/// Breaks: say that a review waits before its member gave a verdict; name the merge after `changes`; or go on after a push.
#[test]
fn a_review_waits_for_whose_move_its_verdict_makes_it() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-row", "developer", "claude")?;
    let linked = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    desk.write_as("developer", linked)?;
    desk.write_as("developer", approve(URL, "developer", &[]))?;
    let review = Action::review("developer", pull(URL).into());
    let name = review.act.short();
    desk.co("dev-row").given_to("c-1", [review])?;
    assert_eq!(desk.chat()?, told(&name, None));
    let verdict = approve(URL, "developer", &[]);
    for (decision, waits) in [
        (Decision::Changes, "its author"),
        (Decision::Approve, "its merge"),
    ] {
        let given = Verdict {
            decision,
            ..verdict.clone()
        };
        desk.write_as("dev-row", given)?;
        assert_eq!(desk.chat()?, told(&name, Some(waits)));
    }
    let pushed = Verdict {
        sha: Some("fedcba9876543210fedcba9876543210fedcba98".parse()?),
        ..verdict
    };
    desk.write_as("developer", pushed)?;
    assert_eq!(desk.chat()?, told(&name, None));
    Ok(())
}
