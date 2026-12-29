//! Which row of its sender's an ask is about.

use co_core::{
    PrLinked,
    PrRow,
};
use co_fixtures::{
    pr,
    tasks::pull,
};
use co_messages::msg::acted::AskedAct;
use co_review::{
    asked_row::AskedRow,
    wanted::Wanted,
};
use co_store::order::Subtask;

use crate::fixture::{
    Desk,
    Outcome,
    also,
};

/// A take of `row` without another beside it, by a member that may have one in work.
fn alone(row: &str) -> Wanted {
    let mut wanted = also(row);
    wanted.said.alone = Some("one at a time".to_owned());
    wanted
}

impl Desk {
    /// What an ask of dev-row's with `text` is about, `said` by its `--row`, in the words its sender reads.
    fn ask_of_dev_row(&self, said: Option<&str>, text: &str) -> Outcome<AskedRow> {
        let said = said.map(str::parse::<Subtask>).transpose()?;
        Ok(self.co("dev-row").asked_row(said, &[], text)?)
    }
}

/// Breaks: take a mistyped row for one that waits; or a row that ended for one that no plan has.
#[test]
fn an_act_on_a_row_that_no_plan_has_is_told() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-row", "developer", "claude")?;
    desk.plan(&[("A", "free (developer)", "any", "done")])?;
    let asked = |row: &str| -> Outcome<AskedRow> {
        let acts = [AskedAct::End(row.parse()?)];
        Ok(desk.co("dev-row").asked_row(None, &acts, "Is it over?")?)
    };
    assert_eq!(asked(&format!("{}/A", desk.task))?, AskedRow::NoneHeld);
    for row in [format!("{}/Aa", desk.task), "T-0999/A".to_owned()] {
        assert_eq!(asked(&row)?, AskedRow::Unplanned(row.parse()?));
    }
    Ok(())
}

/// Breaks: read a step before the one above it; read the text before the acts; take a row that the sender does not hold, one that it holds no more, or one
/// of two; or guess where nothing tells the row.
#[test]
fn an_ask_is_about_the_row_that_its_sender_names_or_else_its_text_does() -> Outcome {
    let desk = Desk::open()?;
    for key in ["dev-row", "dev-two"] {
        desk.hire(key, "developer", "claude")?;
    }
    desk.plan(&[
        ("A", "free (developer)", "any", "open"),
        ("B", "free (developer)", "any", "open"),
        ("C", "free (developer)", "any", "open"),
    ])?;
    let of =
        |row: &str| -> Outcome<Subtask> { Ok(format!("{}/{row}", desk.task).parse()?) };
    let (a, b, c) = (of("A")?, of("B")?, of("C")?);
    let one = |row: &Subtask| AskedRow::One(row.clone());

    assert_eq!(
        desk.ask_of_dev_row(None, "Which bell?")?,
        AskedRow::NoneHeld
    );
    assert_eq!(
        desk.ask_of_dev_row(None, &format!("{c} is free?"))?,
        AskedRow::NoneHeld
    );
    let refused = desk.ask_of_dev_row(Some(&a.to_string()), "Which bell?");
    let refused = refused.err().ok_or("no row is held")?.to_string();
    assert!(refused.contains("you hold none"), "{refused}");

    desk.co("dev-row").take(desk.id(), alone("A"))?;
    desk.co("dev-two").take(desk.id(), alone("C"))?;
    assert_eq!(
        desk.ask_of_dev_row(None, "Which bell?")?,
        one(&a),
        "its only row"
    );
    assert_eq!(
        desk.ask_of_dev_row(None, &format!("{c} is yours?"))?,
        one(&a)
    );

    desk.co("dev-row").take(desk.id(), alone("B"))?;
    let both = AskedRow::OneOf([a.clone(), b.clone()].into());
    assert_eq!(desk.ask_of_dev_row(None, "Which bell?")?, both);
    assert_eq!(
        desk.ask_of_dev_row(None, &format!("{b}: which bell?"))?,
        one(&b)
    );
    assert_eq!(
        desk.ask_of_dev_row(None, &format!("{a} before {b}?"))?,
        both
    );
    let text = format!("{b}: which bell?");
    assert_eq!(
        desk.ask_of_dev_row(Some(&a.to_string()), &text)?,
        one(&a),
        "it is said"
    );
    let refused = desk.ask_of_dev_row(Some(&c.to_string()), &text);
    let refused = refused.err().ok_or("it is dev-two's")?.to_string();
    assert!(refused.contains(&format!("you hold {a}, {b}")), "{refused}");

    let link = |number: &str, rows: &[&str]| -> Outcome {
        let linked = PrLinked {
            url: pull(number).into(),
            author: "local_dev-row".to_owned(),
        };
        desk.write_as("dev-row", linked)?;
        let (first, beside) = rows.split_first().ok_or("no row")?;
        let named = PrRow {
            url: pull(number).into(),
            row: (*first).to_owned(),
            beside: beside.iter().map(|row| (*row).to_owned()).collect(),
        };
        desk.write_as("dev-row", named)?;
        Ok(())
    };
    let (of_b, of_both) = (pr!(21), pr!(22));
    link(of_b, &["B"])?;
    link(of_both, &["A", "B"])?;
    assert_eq!(
        desk.ask_of_dev_row(None, &format!("Does {of_b} hold?"))?,
        one(&b)
    );
    assert_eq!(
        desk.ask_of_dev_row(None, &format!("Does {of_both} hold?"))?,
        both
    );
    let text = format!("{a}: does {of_b} hold?");
    assert_eq!(
        desk.ask_of_dev_row(None, &text)?,
        one(&a),
        "the row before the request"
    );
    let for_act = |act| desk.co("dev-row").asked_row(None, &[act], &text);
    assert_eq!(
        for_act(AskedAct::Take(b.clone()))?,
        one(&b),
        "an act's row before the text's"
    );
    assert_eq!(
        for_act(AskedAct::Verdict(pull(of_b).into()))?,
        one(&b),
        "an act's request before the text's row"
    );
    assert_eq!(for_act(AskedAct::Take(c))?, one(&a), "none of its own");
    Ok(())
}
