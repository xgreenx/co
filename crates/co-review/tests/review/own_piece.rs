//! Which acts are of the piece that their member's chat works on.

use co_core::{
    Every,
    ForWhom,
    TakeSaid,
    Taken,
};
use co_fixtures::tasks::{
    linked,
    pull,
};
use co_review::own_piece::{
    ActOn,
    GoesOn,
    Piece,
};

use crate::{
    fixture::{
        Desk,
        Outcome,
    },
    fresh::{
        HEARD,
        desk,
        takes,
    },
};

/// The request of rows A and B, which dev-row wrote, and one of another member.
const OWN: &str = "https://github.com/acme/shop/pull/12";
const OTHERS: &str = "https://github.com/acme/shop/pull/21";

/// Dev-row has the rows A and B of one take and C, wrote the request of A, and Z is over.
fn at_work(exchanged: &str) -> Outcome<(Desk, tempfile::TempDir)> {
    let build = tempfile::tempdir()?;
    let set = format!("for = {exchanged}\nbegins = \"exchange-begins.jsonl\"\n");
    let desk = desk(ForWhom::Every(Every::All))?;
    let desk = desk.with_settings(build.path(), "exchange.toml", &set)?;
    let taken = "dev-row (took; was free (developer))";
    desk.plan(&[
        ("A", taken, "any", "open"),
        ("B", taken, "any", "open"),
        ("C", taken, "any", "open"),
        ("Z", taken, "any", "done"),
        ("F", "free (developer)", "any", "open"),
    ])?;
    let beside = Taken {
        said: TakeSaid {
            joins: Some("A".to_owned()),
            ..TakeSaid::default()
        },
        ..takes("B")
    };
    for take in [takes("Z"), takes("A"), beside, takes("C")] {
        desk.write_as("dev-row", take)?;
    }
    desk.write_as("dev-row", linked(OWN))?;
    let row = co_core::PrRow {
        url: pull(OWN).into(),
        row: "A".to_owned(),
        beside: Vec::new(),
    };
    desk.write_as("dev-row", row)?;
    desk.begins("dev-row", "c-1", HEARD, true)?;
    Ok((desk.later(), build))
}

impl Desk {
    /// The piece that the act of dev-row `on` that is of, while it has a seat on `seat`; none where it goes on in its chat.
    fn strange(&self, on: &ActOn, seat: &str) -> Outcome<Option<Piece>> {
        Ok(self.goes_on(on, seat)?.elsewhere())
    }

    /// Where the act of dev-row `on` that goes on, while it has a seat on `seat`.
    fn goes_on(&self, on: &ActOn, seat: &str) -> Outcome<GoesOn<Piece>> {
        let roster = self.store().reading().roster()?;
        let member = roster.by_session("local_dev-row").ok_or("no member")?;
        let has_seat = |change: &co_core::ChangeName| *change == pull(seat).into();
        Ok(self
            .co("dev-row")
            .strange_to((member, &roster), on, has_seat)?)
    }

    fn act_on(&self, row: &str) -> ActOn {
        ActOn::work().rows(self.id(), [&row.to_owned()])
    }

    fn of_row(&self, row: &str) -> Option<Piece> {
        let mut rows = self.act_on(row).rows;
        rows.pop().map(Piece::Row)
    }
}

/// Breaks: go by what the member took last and not by what its conversation was given, and the next row is worked on over the
/// memory of this one; ask for the row itself alone, and one taken with it is sent away; or refuse what no take would open.
#[test]
fn work_goes_on_in_the_conversation_that_was_given_it() -> Outcome {
    let (desk, _build) = at_work("\"all\"")?;
    let work = |url: &str| ActOn::work().change(pull(url).into());
    assert_eq!(
        desk.strange(&desk.act_on("C"), OTHERS)?,
        None,
        "given nothing"
    );

    desk.gives("dev-row", &["A"])?;
    for (act, of) in [
        (desk.act_on("A"), None),
        (desk.act_on("B"), None),
        (work(OWN), None),
        (desk.act_on("C"), desk.of_row("C")),
        (desk.act_on("Z"), None),
        (desk.act_on("F"), None),
        (work(OTHERS), None),
    ] {
        assert_eq!(desk.strange(&act, OTHERS)?, of, "{act:?}");
    }

    let (desk, _build) = at_work("\"all\"")?;
    desk.gives("dev-row", &["C"])?;
    assert_eq!(desk.strange(&work(OWN), OTHERS)?, desk.of_row("A"));
    // Nobody can tell of a change without a row, and one of a row that nobody took is no other piece of the member's.
    for (act, whose) in [
        (desk.act_on("C"), GoesOn::Here),
        (desk.act_on("F"), GoesOn::Here),
        (work(OTHERS), GoesOn::Unknown),
    ] {
        assert_eq!(desk.goes_on(&act, OTHERS)?, whose, "{act:?}");
    }
    // One request may hold several pieces.
    let both = desk.act_on("C").change(pull(OWN).into());
    assert_eq!(desk.strange(&both, OTHERS)?, None);
    Ok(())
}

/// Breaks: let the author mend from the conversation of the review alone; have a reviewer judge over the memory of its own row;
/// or send an author's self-review away from the work.
#[test]
fn a_verdict_comes_from_the_review_and_the_author_s_from_the_work_too() -> Outcome {
    let judges = |url: &str| ActOn::judges(pull(url).into());
    let review = |url: &str| Some(Piece::Review(pull(url).into()));

    let (desk, _build) = at_work("\"all\"")?;
    desk.gives("dev-row", &["A"])?;
    assert_eq!(desk.strange(&judges(OWN), OWN)?, None, "its self-review");
    assert_eq!(desk.strange(&judges(OTHERS), OTHERS)?, review(OTHERS));
    assert_eq!(desk.strange(&judges(OTHERS), OWN)?, None, "it has no seat");

    let (desk, _build) = at_work("\"all\"")?;
    for reviewed in ["12", "21"] {
        let action = format!("developer/review/acme/shop#{reviewed}");
        desk.gives_actions("dev-row", vec![action.parse()?])?;
    }
    assert_eq!(desk.strange(&judges(OWN), OWN)?, None);
    assert_eq!(desk.strange(&judges(OTHERS), OTHERS)?, None);
    let mend = ActOn::work().change(pull(OWN).into());
    assert_eq!(desk.strange(&mend, OWN)?, desk.of_row("A"));
    Ok(())
}

/// Break: go by the reviews alone, and a word on a decision about a change, given in the conversation that was made for it, is
/// sent to a review.
#[test]
fn a_word_on_a_decision_is_given_where_it_was_asked() -> Outcome {
    let (desk, _build) = at_work("\"all\"")?;
    desk.gives_actions("dev-row", vec!["developer/cover/acme/shop#21".parse()?])?;
    let judges = |url: &str| ActOn::judges(pull(url).into());
    assert_eq!(desk.strange(&judges(OTHERS), OTHERS)?, None);
    let other = "https://github.com/acme/shop/pull/22";
    let review = Piece::Review(pull(other).into());
    assert_eq!(desk.strange(&judges(other), other)?, Some(review));
    Ok(())
}

/// Break: refuse an act in a chat that no take moves.
#[test]
fn a_chat_that_nobody_exchanges_does_all_its_member_has() -> Outcome {
    let (desk, _build) = at_work("[]")?;
    desk.gives("dev-row", &["A"])?;
    assert_eq!(desk.strange(&desk.act_on("C"), OTHERS)?, None);
    Ok(())
}
