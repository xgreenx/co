//! What a row builds otherwise than an order of the owner's says: it rests until they agreed, its taker answers before the word is
//! shown, and no request of it goes in before.

use std::fs;

use co_core::{
    DecisionId,
    DifferenceId,
    Instead,
    SaidPoint,
};
use co_fixtures::tasks::{
    HEAD,
    URL,
};
use co_ledger::decisions::{
    Difference,
    DifferenceState,
    On,
    Place as SentencePlace,
    Placed,
    RowText,
    WordGiven,
};
use co_store::{
    log::LogRow as _,
    spec::FeatureName,
    task::Tasks as _,
};

use crate::{
    answers::{
        Case,
        Changed,
        Entry,
        ONE,
    },
    fixture::Outcome,
    merge,
    pointed::{
        AS_ASKED,
        FIRST,
        HELD,
    },
};

impl Case {
    fn log(&self) -> std::path::PathBuf {
        self.desk.store().root().join("decisions/events.jsonl")
    }

    /// P-0001 owes a word from now on.
    fn owes(&self) -> Outcome {
        let log = fs::read_to_string(self.log())?;
        let owes = log.replacen(
            r#""id": "P-0001""#,
            r#""id": "P-0001", "owes_word": true"#,
            1,
        );
        assert_ne!(owes, log);
        Ok(fs::write(self.log(), owes)?)
    }

    /// A word on P-0001 as `with` makes it of an empty one.
    fn word(&self, with: impl FnOnce(WordGiven) -> WordGiven) -> Outcome {
        let order: DecisionId = "P-0001".parse()?;
        let word = with(WordGiven {
            order,
            places: Vec::new(),
            otherwise: Vec::new(),
            again: Vec::new(),
            dropped: Vec::new(),
            rows: Vec::new(),
            by: "dry-lead".to_owned(),
            at: "2026-12-01T11:00:00+00:00".parse()?,
        });
        let log = fs::read_to_string(self.log())?;
        Ok(fs::write(self.log(), log + &word.line().line()? + "\n")?)
    }

    fn text_of(&self, row: &str) -> Outcome<RowText> {
        let plan = self.desk.store().plan(&self.desk.task)?;
        let found = plan.every().iter().find(|one| one.id() == row);
        Ok(RowText::of(self.desk.id(), found.ok_or("the row")?))
    }

    /// The marks are shown as a count, P-0001/d1, on each row that builds them.
    fn counts(&self) -> Outcome {
        let feature = FeatureName {
            task: Some(self.desk.id().clone()),
            name: "Marks".to_owned(),
        };
        let count = Difference {
            id: d1()?,
            on: On::Feature(feature),
            instead: Instead {
                proposed: "a count".to_owned(),
                why: "a list is long".to_owned(),
            },
            rows: Vec::new(),
            not_built: false,
        };
        self.word(|word| WordGiven {
            otherwise: vec![count],
            ..word
        })
    }

    /// The owner's word on P-0001/d1 is `state`.
    fn owner_says(&self, state: DifferenceState) -> Outcome {
        let states = [(d1()?, state)].into_iter().collect();
        self.desk.questions.4.replace(states);
        Ok(())
    }

    /// `dev-a` answers `said` for `Oven` once the word was shown: what goes to the owner then.
    fn says_again(&self, said: &str) -> Outcome<String> {
        let said: SaidPoint = said.parse()?;
        let mut co = self.desk.co("dev-a");
        let answers = co.answers_named(self.desk.id(), &["Oven"], &[said])?;
        co.answer_points(self.desk.id(), &["Oven"], &answers)?;
        let put = co.put_points(self.desk.id(), "Oven", &self.desk.owner, true)?;
        Ok(put.to_string())
    }

    fn asked(&self) -> usize {
        self.desk.owner.0.borrow().len()
    }

    /// Why the merge of the request waits.
    fn stopped(&self) -> Outcome<String> {
        let stops = self.stops()?;
        let whys: Vec<String> = stops.into_iter().map(|stop| stop.why).collect();
        Ok(whys.join("\n"))
    }
}

fn d1() -> Outcome<DifferenceId> {
    Ok("P-0001/d1".parse()?)
}

const ANSWERS: [&str; 2] = ["P-0001.1=as asked", "P-0002.1=as asked"];

/// Breaks: offer or give a row before the word on its order is whole, or before the owner agreed to what it does otherwise; or keep it
/// after; or hold one while the settings ask for no word.
#[test]
fn a_row_rests_until_the_word_on_its_order_is_whole() -> Outcome {
    let mut case = Case::of_free_rows()?;
    case.owes()?;
    let offered = case.offered()?;
    assert!(
        offered.iter().any(|row| row == "Oven"),
        "it is switched off"
    );
    case = Case::of_free_rows()?;
    case.desk = case.desk.asking_word();
    let is_offered =
        || -> Outcome<bool> { Ok(case.offered()?.iter().any(|row| row == "Oven")) };
    assert!(is_offered()?, "an order from before the word");
    case.owes()?;
    assert!(!is_offered()?);
    let refused = case.takes("Oven", &ANSWERS)?;
    for part in [
        "rests: a sentence of P-0001 has no place",
        "--otherwise nothing",
    ] {
        assert!(refused.contains(part), "{part}: {refused}");
    }
    let oven = case.text_of("Oven")?;
    case.word(|word| WordGiven {
        places: vec![Placed {
            sentence: "Talk too.".to_owned(),
            place: SentencePlace::Settled,
            left: vec!["Talk too.".to_owned()],
        }],
        rows: vec![oven],
        ..word
    })?;
    assert_eq!(case.rests("Oven")?, None);
    assert!(is_offered()?);

    case.counts()?;
    for (state, says) in [
        (
            DifferenceState::NotAsked,
            "is not asked about P-0001/d1 yet",
        ),
        (DifferenceState::Waits, "P-0001/d1 waits for"),
        (DifferenceState::Refused, "--drop d1"),
    ] {
        case.owner_says(state)?;
        let rests = case.rests("Oven")?.ok_or("it goes on")?;
        assert!(rests.contains(says), "{rests}");
        assert!(!is_offered()?, "{rests}");
    }
    case.owner_says(DifferenceState::Agreed)?;
    assert_eq!(case.rests("Oven")?, None);
    assert!(is_offered()?);
    assert_eq!(case.takes("Oven", &ANSWERS)?, "");

    case.owner_says(DifferenceState::Refused)?;
    let rests = case.rests("Oven")?.ok_or("a row in work goes on")?;
    assert!(rests.contains("--drop d1"), "{rests}");
    Ok(())
}

/// Breaks: show the word before the first answer, or keep still that there is one; ask the owner about a `changed` that may be what they
/// agreed to; ask about one that is; or not ask about another.
#[test]
fn whoever_takes_a_row_answers_before_the_word_is_shown() -> Outcome {
    let mut case = Case::of_free_rows()?;
    case.desk = case.desk.asking_word();
    case.counts()?;
    case.owner_says(DifferenceState::Agreed)?;
    let asked = case.takes("Oven", &[])?;
    assert!(
        asked.contains("A word on P-0001 was given; it comes after your answer."),
        "{asked}"
    );
    assert!(!asked.contains("a count"), "{asked}");

    let other = "P-0001.1=changed: a sum; why: a list is long";
    assert_eq!(case.takes("Oven", &[other, ANSWERS[1]])?, "");
    let put = case.put("Oven")?;
    assert!(put.contains("P-0001.1=agreed d1"), "{put}");
    assert_eq!(case.asked(), 0, "first they read the word");
    assert!(case.rests("Oven")?.is_some());
    let told = case.desk.co("dev-a").word_told(case.desk.id(), ["Oven"])?;
    assert!(told.contains("a count; why: a list is long"), "{told}");

    let wrong = case
        .says_again("P-0001.1=agreed d2")
        .expect_err("none such");
    assert!(
        wrong.to_string().contains("does not stand on this row"),
        "{wrong}"
    );
    assert_eq!(case.says_again("P-0001.1=agreed d1")?, "");
    assert_eq!(case.asked(), 0);
    assert_eq!(
        case.kept("Oven")?[0],
        "P-0001.1=changed: a count; why: a list is long"
    );
    assert_eq!(case.rests("Oven")?, None);

    let put = case.says_again(other)?;
    assert!(
        put.starts_with("Q-0101 asks the owner about P-0001.1"),
        "{put}"
    );
    assert_eq!(case.asked(), 1, "theirs is another");
    Ok(())
}

/// Breaks: let a request be approved or merged while the owner did not agree to what its row does otherwise; ask them again about it in the
/// review; take one that stands for a dropped one where the request is the row's design; or go on with an answer whose difference a
/// word dropped.
#[test]
fn a_request_waits_until_the_owner_agreed_to_each_difference() -> Outcome {
    let built = || -> Outcome<Case> {
        let mut case = Case::of_points()?;
        case.github = merge::github();
        case.push(HEAD, ONE);
        case.desk = case.desk.approved(URL)?.later().asking_word();
        case.counts()?;
        Ok(case)
    };
    let (case, seated) = (built()?, built()?);
    seated.seats()?;
    let count = Entry {
        changed: Some(Changed {
            proposed: "a count",
            why: "a list is long",
        }),
        ..FIRST
    };
    for one in [&case, &seated] {
        one.link("developer", Some(&[count, AS_ASKED[1]]))?;
    }
    assert_eq!(case.asked(), 0, "the difference asks by itself");

    for (state, says) in [
        (DifferenceState::Waits, "P-0001/d1 waits for"),
        (DifferenceState::Refused, "--drop d1"),
    ] {
        case.owner_says(state)?;
        let stopped = case.stopped()?;
        assert!(stopped.contains(says), "{stopped}");
        seated.owner_says(state)?;
        let approve = seated.approve("team-lead", &HELD)?;
        assert!(approve.contains(says), "{approve}");
    }
    case.owner_says(DifferenceState::Agreed)?;
    let stopped = case.stopped()?;
    assert!(!stopped.contains("P-0001/d1"), "{stopped}");

    let stream = case.text_of("Stream")?;
    let dropped = vec![d1()?];
    case.word(|word| WordGiven {
        rows: vec![stream],
        dropped,
        ..word
    })?;
    case.owner_says(DifferenceState::Refused)?;
    let stopped = case.stopped()?;
    assert!(
        stopped.contains("was dropped: answer the point again"),
        "{stopped}"
    );
    let again = case
        .link("developer", Some(&[count]))
        .expect_err("it was refused");
    assert!(
        again.to_string().contains("does not stand on this row"),
        "{again}"
    );
    case.link("developer", Some(&[AS_ASKED[0]]))?;
    let stopped = case.stopped()?;
    assert!(!stopped.contains("P-0001/d1"), "{stopped}");
    Ok(())
}
