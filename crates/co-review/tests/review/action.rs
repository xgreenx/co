//! What the conversation of a member was given, as the staff log holds it.

use std::{
    slice,
    time::Duration,
};

use co_core::{
    ActionSummed,
    At,
    Body,
    PrJoined,
    PrLinked,
    Summed,
    TEAM_LEAD,
    TakeSaid,
    Taken,
    WentBack,
};
use co_fixtures::tasks::{
    AT,
    REPO,
    URL,
    pull,
    takes,
};
use co_review::summary::SummaryOf;
use co_store::{
    action::Action,
    log::LogRow as _,
    roster::{
        Began,
        Change,
        Holds,
        Lent,
        Roster,
    },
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

/// Breaks: keep the daemon's word that it began a conversation for one action once that was given another; give it back to a line
/// that leaves the other out again; or lose it where another chat was given the action in between.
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
        given: Vec::new(),
    }))?;
    let begun = || -> Outcome<Option<Action>> {
        Ok(Roster::of(desk.store())?.begun_for(own).cloned())
    };
    desk.hire("dev-two", "developer", "claude")?;
    let co = desk.co("dev-row");
    co.given_to("c-1", [review.clone()])?;
    assert_eq!(
        begun()?.as_ref(),
        Some(&review),
        "its take says nothing new"
    );
    desk.co("dev-two").given_to("c-2", [review.clone()])?;
    co.given_to("c-1", [review.clone()])?;
    assert_eq!(begun()?.as_ref(), Some(&review), "it was given it again");
    let roster = Roster::of(desk.store())?;
    assert!(
        !roster.content(&review).1,
        "its take tells nothing of another's"
    );
    co.given_to("c-1", [menu])?;
    assert_eq!(begun()?, None);
    desk.staff(Change::Holds(Holds {
        at,
        session: own.to_owned(),
        conversation: "c-1".to_owned(),
        actions: vec![review],
        begun: false,
        given: Vec::new(),
    }))?;
    assert_eq!(begun()?, None, "a member's line begins nothing");
    Ok(())
}

/// A chat takes a question on beside a row that another member took since, which leaves the question alone in the line. Breaks: say
/// that the daemon began the conversation for it; lose the question to a take of the same, or keep it once the conversation was
/// given something else; or take it on where another chat is on its way there.
#[test]
fn a_question_taken_on_beside_other_work_is_not_what_a_conversation_was_begun_for()
-> Outcome {
    let desk = Desk::open()?;
    for key in ["dev-one", "dev-two"] {
        desk.hire(key, "developer", "claude")?;
    }
    desk.plan(&[("A", "free (developer)", "any", "open")])?;
    let row: Action = format!("developer/work/{}/A", desk.id()).parse()?;
    let fees: Action = format!("developer/research/{}/Fees", desk.id()).parse()?;
    let own = "local_dev-one";
    desk.staff(Change::Began(Began {
        at: AT.parse()?,
        session: own.to_owned(),
        conversation: "c-1".to_owned(),
        empty: true,
    }))?;
    let mut co = desk.co("dev-one");
    co.take(desk.id(), "A")?;
    co.given_to("c-1", [row.clone()])?;
    desk.write_as("dev-two", takes("A"))?;

    let on_its_way = co.answers_beside((own, "c-1"), &fees, || Ok(true));
    assert!(on_its_way.is_err());
    co.answers_beside((own, "c-1"), &fees, || Ok(false))?;
    let answers = || -> Outcome<Vec<Action>> {
        let roster = Roster::of(desk.store())?;
        assert_eq!(roster.begun_for(own), None);
        Ok(roster.answers(own).cloned().collect())
    };
    let roster = Roster::of(desk.store())?;
    assert_eq!(roster.known_to(own, "c-1"), slice::from_ref(&fees));
    assert_eq!(answers()?, slice::from_ref(&fees));
    desk.staff(Change::Holds(Holds {
        at: AT.parse()?,
        session: own.to_owned(),
        conversation: "c-1".to_owned(),
        actions: vec![fees.clone()],
        begun: false,
        given: vec![fees.clone()],
    }))?;
    assert_eq!(answers()?, slice::from_ref(&fees), "the same again");
    let bell: Action = "developer/review/acme/shop#7".parse()?;
    co.given_to("c-1", [bell])?;
    assert_eq!(answers()?, []);
    Ok(())
}

/// Break: write no line for what the conversation knows already, and whoever takes a review again after another reader counts as
/// the one before.
#[test]
fn who_takes_a_review_again_has_it_last() -> Outcome {
    let desk = Desk::open()?;
    for key in ["dev-one", "dev-two"] {
        desk.hire(key, "developer", "claude")?;
    }
    let review: Action = "developer/review/acme/shop#7".parse()?;
    let other: Action = "developer/review/acme/shop#8".parse()?;
    let first = || -> Outcome<String> {
        let roster = Roster::of(desk.store())?;
        let first = roster.holding(&review).into_iter().next();
        Ok(first.ok_or("nobody has it")?.session.to_owned())
    };
    let all = [review.clone(), other];
    desk.co("dev-one").given_to("c-1", all.clone())?;
    desk.co("dev-two").given_to("c-2", [review.clone()])?;
    assert_eq!(first()?, "local_dev-two");
    desk.co("dev-one").given_to("c-1", [review.clone()])?;
    assert_eq!(first()?, "local_dev-one");
    let roster = Roster::of(desk.store())?;
    assert_eq!(roster.known_to("local_dev-one", "c-1"), all);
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
    let review = Action::review("developer", pull(URL).into());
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

/// Break: go by what a chat was given alone, though the take of a lead writes no such line.
#[test]
fn who_had_a_row_before_its_last_take_says_nothing_of_it() -> Outcome {
    let mut desk = Desk::open()?;
    desk.hire("dev-one", "developer", "claude")?;
    desk.hire(TEAM_LEAD, TEAM_LEAD, "claude")?;
    desk.plan(&[("A", "free (developer)", "any", "open")])?;
    desk.co("dev-one").take(desk.id(), "A")?;
    let row: Action = format!("developer/work/{}/A", desk.id()).parse()?;
    desk.co("dev-one").given_to("c-1", [row])?;
    desk.co("dev-one").sum_up(desk.id(), "A", "Half of it.")?;
    desk = desk.later();
    desk.plan(&[("A", "free (team-lead)", "any", "open")])?;
    desk.co(TEAM_LEAD).take(desk.id(), "A")?;
    assert!(desk.co("dev-one").sum_up(desk.id(), "A", "Mine.").is_err());
    Ok(())
}

/// Breaks: go by a line that a member wrote of its own chat, though another took the row; or take one that is dated ahead, which
/// stays the newest.
#[test]
fn who_did_not_take_a_row_says_nothing_of_it() -> Outcome {
    let desk = Desk::open()?;
    for key in ["dev-one", "dev-two"] {
        desk.hire(key, "developer", "claude")?;
    }
    desk.plan(&[("A", "free (developer)", "any", "open")])?;
    desk.co("dev-one").take(desk.id(), "A")?;
    let row: Action = format!("developer/work/{}/A", desk.id()).parse()?;
    desk.co("dev-one").given_to("c-1", [row.clone()])?;
    desk.co("dev-two").given_to("c-2", [row])?;
    let refused = desk
        .co("dev-two")
        .sum_up(desk.id(), "A", "Nothing is left.");
    refused.expect_err("another took it");
    let mut case = Case::of(desk)?;
    case.runs = Some("c-2");
    let summed = Summed {
        row: "A".to_owned(),
        text: "Half of it.".to_owned(),
    };
    let back = WentBack {
        row: "A".to_owned(),
        leaves: "c-3".to_owned(),
    };
    for (key, may) in [("dev-one", true), ("dev-two", false)] {
        for body in [Body::from(summed.clone()), back.clone().into()] {
            let line = case.event(key, body)?;
            let handed = case.adds(key, &case.log(), &line)?;
            assert_eq!(handed.is_ok(), may, "{key}: {handed:?}");
        }
    }
    case.desk.seats("dev-two", "developer", &pull(URL))?;
    let now = case.desk.store().reading().now();
    for (at, may) in [(now, true), (now + Duration::from_secs(60), false)] {
        let holds = Change::Holds(Holds {
            at: at.into(),
            session: "local_dev-two".to_owned(),
            conversation: "c-2".to_owned(),
            actions: vec![Action::review("developer", pull(URL).into())],
            begun: false,
            given: Vec::new(),
        });
        let began = Change::Began(Began {
            at: at.into(),
            session: "local_dev-two".to_owned(),
            conversation: "c-2".to_owned(),
            empty: false,
        });
        for line in [holds, began] {
            let taken = case.adds("dev-two", "staff/events.jsonl", &line.line()?)?;
            assert_eq!(taken.is_ok(), may, "{line:?}: {taken:?}");
        }
    }
    Ok(())
}

/// Breaks: refuse the summary to the chat that the daemon lent the conversation of a row or a review, by the command or by the
/// hand-in; let it speak of any other piece, or do more than that; or let it go on once the conversation went back.
#[test]
fn who_has_a_lent_conversation_sums_up_what_it_was_lent_for() -> Outcome {
    let desk = Desk::open()?;
    for key in ["dev-one", "dev-two"] {
        desk.hire(key, "developer", "claude")?;
    }
    desk.plan(&[
        ("A", "free (developer)", "any", "open"),
        ("B", "free (developer)", "any", "open"),
    ])?;
    desk.write_as("developer", linked())?;
    desk.write_as("dev-one", takes("A"))?;
    desk.write_as("dev-one", takes("B"))?;
    let row: Action = format!("developer/work/{}/A", desk.id()).parse()?;
    let review = Action::review("developer", pull(URL).into());
    desk.co("dev-one")
        .given_to("c-1", [row.clone(), review.clone()])?;
    let case = Case::of(desk)?;
    for (actions, may) in [(vec![row, review.clone()], true), (Vec::new(), false)] {
        case.desk.staff(Change::Lent(Lent {
            at: AT.parse()?,
            session: "local_dev-two".to_owned(),
            folder: "/dev".to_owned(),
            actions,
        }))?;
        for (row, may) in [("A", may), ("B", false)] {
            let said = case.desk.co("dev-two").sum_up(case.desk.id(), row, "Half.");
            assert_eq!(said.is_ok(), may, "{row}: {said:?}");
            let summed = Summed {
                row: row.to_owned(),
                text: "Half.".to_owned(),
            };
            let line = case.event("dev-two", summed)?;
            let handed = case.adds("dev-two", &case.log(), &line)?;
            assert_eq!(handed.is_ok(), may, "{row}: {handed:?}");
        }
        let said = case.desk.co("dev-two").sum_up_action(&review, "Half.");
        assert_eq!(said.is_ok(), may, "{said:?}");
        let summed = ActionSummed {
            action: review.to_string(),
            text: "Half.".to_owned(),
        };
        let line = case.event("dev-two", summed)?;
        let handed = case.adds("dev-two", &case.log(), &line)?;
        assert_eq!(handed.is_ok(), may, "{handed:?}");
        let back = WentBack {
            row: "A".to_owned(),
            leaves: "c-3".to_owned(),
        };
        let line = case.event("dev-two", back)?;
        assert!(case.adds("dev-two", &case.log(), &line)?.is_err());
    }
    Ok(())
}

/// Breaks: let a lead write over the words of who took a row, which the command refuses; or refuse them to a lead that took it.
#[test]
fn a_lead_sums_up_the_rows_it_took_alone() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-one", "developer", "claude")?;
    desk.hire(TEAM_LEAD, TEAM_LEAD, "claude")?;
    desk.plan(&[
        ("A", "free (developer)", "any", "open"),
        ("B", "free (team-lead)", "any", "open"),
    ])?;
    desk.co("dev-one").take(desk.id(), "A")?;
    desk.co(TEAM_LEAD).take(desk.id(), "B")?;
    let case = Case::of(desk)?;
    for (key, row, may) in [
        ("dev-one", "A", true),
        (TEAM_LEAD, "A", false),
        (TEAM_LEAD, "B", true),
    ] {
        let desk = &case.desk;
        let own = desk.co(key).sum_up(desk.id(), row, "Half of it.");
        assert_eq!(own.is_ok(), may, "{key} {row}: {own:?}");
        let summed = Summed {
            row: row.to_owned(),
            text: "Half of it.".to_owned(),
        };
        let handed = case.adds(key, &case.log(), &case.event(key, summed)?)?;
        assert_eq!(handed.is_ok(), may, "{key} {row}: {handed:?}");
    }
    Ok(())
}

/// Breaks: take a line that gives a chat what is no act of its member's role; or let the author of a change, or another role,
/// say how far its review is.
#[test]
fn nobody_speaks_into_the_review_of_another() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-two", "developer", "claude")?;
    desk.write_as("developer", linked())?;
    let of = |role: &str| Action::review(role, pull(URL).into());
    desk.seats("dev-two", "developer", &pull(URL))?;
    let mut case = Case::of(desk)?;
    case.runs = Some("c-1");
    for (role, may) in [("developer", true), ("security-auditor", false)] {
        let holds = Change::Holds(Holds {
            at: AT.parse()?,
            session: "local_dev-two".to_owned(),
            conversation: "c-1".to_owned(),
            actions: vec![of(role)],
            begun: false,
            given: Vec::new(),
        });
        let taken = case.adds("dev-two", "staff/events.jsonl", &holds.line()?)?;
        assert_eq!(taken.is_ok(), may, "{role}: {taken:?}");
    }
    for (key, role) in [("dev-two", "security-auditor"), ("developer", "developer")] {
        let review = of(role);
        case.desk.co(key).given_to("c-1", [review.clone()])?;
        let own = case.desk.co(key).sum_up_action(&review, "All is read.");
        assert!(own.is_err(), "{key}");
        let summed = ActionSummed {
            action: review.to_string(),
            text: "All is read.".to_owned(),
        };
        let line = case.event(key, summed)?;
        assert!(case.adds(key, &case.log(), &line)?.is_err(), "{key}");
    }
    Ok(())
}

/// Break: refuse the summary of its review to an author whose conversation was begun for it.
#[test]
fn an_author_that_reviews_apart_says_how_far_it_is() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("developer", "developer", "claude")?;
    desk.write_as("developer", linked())?;
    desk.begins_review("developer", "developer", &pull(URL))?;
    let review = Action::review("developer", pull(URL).into());
    desk.co("developer")
        .sum_up_action(&review, "Half is read.")?;
    let case = Case::of(desk)?;
    let summed = ActionSummed {
        action: review.to_string(),
        text: "All is read.".to_owned(),
    };
    let line = case.event("developer", summed)?;
    assert_eq!(case.adds("developer", &case.log(), &line)?, Ok(()));
    Ok(())
}

/// Breaks: look for who wrote a part of a request in the task of the request alone, where a row of another task brought it.
#[test]
fn who_wrote_a_part_by_another_task_says_nothing_of_the_review() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-two", "developer", "claude")?;
    desk.write_as("developer", linked())?;
    let other = desk.open_task("Roofs")?;
    let taken = Taken {
        role: "developer".to_owned(),
        member: "local_dev-two".to_owned(),
        name: "dev-two".to_owned(),
        row: "Roof".to_owned(),
        repos: vec![REPO.to_owned()],
        word: None,
        leaves: None,
        said: TakeSaid::default(),
    };
    desk.write_to(&other, "dev-two", taken)?;
    let joined = PrJoined {
        url: pull(URL).into(),
        rows: vec!["Roof".to_owned()],
    };
    desk.write_to(&other, "dev-two", joined)?;
    let review = Action::review("developer", pull(URL).into());
    desk.co("dev-two").given_to("c-1", [review.clone()])?;
    let refused = desk.co("dev-two").sum_up_action(&review, "All is read.");
    refused.expect_err("it wrote a part");
    Ok(())
}
