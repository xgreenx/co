//! What an item that waits for the owner says of itself: read from a command's options, and whole or refused.

use co_core::details::{Belongs, Choice, ChoiceError, Details, Draft, DraftError, Hint, His, Hold, Say};
use co_core::{DecisionId, LONGEST_TEXT};

/// The answer `text`.
fn say(text: &str) -> Say {
    text.parse().expect("an answer")
}

/// A draft with the answers `choices` and every other detail but what stands still.
fn draft(choices: &[&str]) -> Draft {
    let choices = choices.iter().map(|choice| choice.parse().expect("a choice"));
    Draft {
        task: Some(Belongs::Task("T-0001".parse().expect("a task"))),
        step: Some("Drawn.".to_owned()),
        why: Some("The printer waits.".to_owned()),
        act: Some(vec!["Press it.".to_owned()]),
        because: Some("It is cheaper.".to_owned()),
        choices: Some(choices.collect()),
        takes: Some("one press".to_owned()),
        by: Some("no hurry".to_owned()),
        undo: Some("Until it prints.".to_owned()),
        holds: None,
    }
}

/// Break: stop at the first detail missing, or take a blank one for given.
#[test]
fn a_draft_names_every_detail_it_lacks_at_once() {
    let mut lacking = draft(&["yes: it goes live", "no: it waits"]);
    lacking.step = None;
    lacking.act = Some(vec!["Open it.".to_owned(), " ".to_owned()]);
    lacking.undo = Some("  ".to_owned());
    let missing = DraftError::Missing(vec!["--step", "--act", "--undo"]);
    assert_eq!(lacking.over(None, &say("yes")), Err(missing));
}

/// Break: check the act alone, and what follows an answer starts a line of its own.
#[test]
fn a_text_of_two_lines_is_refused() {
    let mut why = draft(&["yes: it goes live", "no: it waits"]);
    why.why = Some("One.\nTwo.".to_owned());
    for lines in [why, draft(&["yes: one\u{2028}two", "no: it waits"])] {
        assert_eq!(lines.over(None, &say("yes")), Err(DraftError::Lines));
    }
}

/// Break: drop the check of the recommended answer, or count an answer given twice as two.
#[test]
fn the_owner_chooses_between_different_answers_and_the_recommended_one_is_among_them() {
    let three = ["the first: red", "the second: blue", "neither: a new one"];
    assert!(draft(&three).over(None, &say("the second")).is_ok());
    for few in [&three[..1], &["yes: red", "yes: blue"]] {
        assert_eq!(draft(few).over(None, &say("yes")), Err(DraftError::Choices), "{few:?}");
    }
    let refused = draft(&three).over(None, &say("yes"));
    assert!(matches!(refused, Err(DraftError::Recommended(..))), "{refused:?}");
}

#[test]
fn an_answer_is_short_and_says_what_follows() {
    let choice: Choice = "yes : it goes live: today ".parse().expect("a choice");
    assert_eq!(choice.to_string(), "yes: it goes live: today");
    let long = "y".repeat(Say::LONGEST + 1);
    for wrong in [
        "yes",
        "yes:",
        ": it goes live",
        "y\nes: it goes live",
        &format!("{long}: it"),
    ] {
        assert!(wrong.parse::<Choice>().is_err(), "{wrong:?}");
    }
}

/// Breaks: keep the decision in the answer's words; write the field where there is none, and every item gets another
/// mark.
#[test]
fn an_answer_names_the_decision_it_replaces() {
    let choice: Choice = "yes (replaces P-0007): it goes live".parse().expect("a choice");
    assert_eq!((choice.say.as_str(), choice.then.as_str()), ("yes", "it goes live"));
    assert_eq!(choice.replaces, Some(DecisionId::after(6)));
    assert_eq!(choice.to_string(), "yes (replaces P-0007): it goes live");
    let wrong = "yes (replaces nothing): it goes live".parse::<Choice>();
    assert_eq!(wrong, Err(ChoiceError::Replaces("nothing".to_owned())));

    let plain: Choice = "yes: it goes live".parse().expect("a choice");
    let kept = serde_json::to_string(&plain).expect("a line");
    assert!(!kept.contains("replaces"), "{kept}");
    assert_eq!(serde_json::from_str::<Choice>(&kept).expect("a choice"), plain);
}

/// Break: read a task's id, or an item's number, as a member's name, and its sign stands on nobody.
#[test]
fn what_stands_still_is_a_member_a_task_s_row_or_an_item() {
    for (text, shown) in [("ada", "ada"), ("T-0001/Menu", "T-0001/Menu"), ("34", "item 34")] {
        assert_eq!(text.parse::<Hold>().map(|hold| hold.to_string()), Ok(shown.to_owned()));
    }
    for wrong in ["", "T-0001", "T-0001/", "Menu/Card", "T-0001/The menu", "-ada"] {
        assert!(wrong.parse::<Hold>().is_err(), "{wrong:?}");
    }
}

/// Break: measure bytes, and a text of other letters is refused at half its length.
#[test]
fn a_text_the_owner_cannot_read_at_once_is_refused() {
    let of = |length| {
        let mut given = draft(&["yes: it goes live", "no: it waits"]);
        given.because = Some("é".repeat(length));
        given.over(None, &say("yes"))
    };
    assert!(of(LONGEST_TEXT).is_ok());
    let refused = of(LONGEST_TEXT + 1);
    assert!(matches!(refused, Err(DraftError::Long(_))), "{refused:?}");
}

/// Break: count a link of an earlier step for none, or one pull request linked twice for two.
#[test]
fn what_may_make_the_owner_ask_back_is_hinted() {
    let hints = |act: &[&str], why: &str| {
        let mut given = draft(&["yes: it goes live", "no: it waits"]);
        given.act = Some(act.iter().map(|&step| step.to_owned()).collect());
        given.why = Some(why.to_owned());
        given.over(None, &say("yes")).expect("whole details").hints()
    };
    let menu = "Open https://github.com/ada/menu/pull/1";
    let card = "Merge https://github.com/ada/menu/pull/2";
    assert_eq!(
        hints(&[menu, "Approve", menu], "The printer waits."),
        Vec::<Hint>::new()
    );
    let read = hints(&["Say yes.", "With a no: read the draft."], "The printer waits.");
    assert_eq!(read, [Hint::Unlinked(2)]);
    assert_eq!(hints(&[menu, card], "The printer waits."), [Hint::Several(2)]);
    assert_eq!(hints(&["Say yes."], "The reason is in the chat."), [Hint::Elsewhere]);
}

/// A log holds details older than `by`. Break: read `by` as always there, and that log doesn't open.
#[test]
fn details_without_an_end_are_read_and_an_edit_asks_for_it() {
    let mut whole = draft(&["yes: it goes live", "no: it waits"]);
    let old = Details {
        by: None,
        ..whole.clone().over(None, &say("yes")).expect("whole details")
    };
    let line = serde_json::to_string(&old).expect("JSON");
    assert_eq!(serde_json::from_str::<Details>(&line).expect("old details"), old);
    whole.by = None;
    assert_eq!(
        whole.over(Some(&old), &say("yes")),
        Err(DraftError::Missing(vec!["--by"]))
    );
}

/// A later co may write another reason. Break: refuse one, and a log with it doesn't open after a step back.
#[test]
fn details_whose_reason_this_co_does_not_know_are_read_without_it() {
    let plain = draft(&["yes: it goes live", "no: it waits"])
        .over(None, &say("yes"))
        .expect("whole details");
    let named = Details {
        his: Some(His::Topic("deploy".to_owned())),
        ..plain.clone()
    };
    let line = serde_json::to_string(&named).expect("JSON");
    assert_eq!(serde_json::from_str::<Details>(&line).expect("details"), named);
    let later = line.replace(r#"{"topic":"deploy"}"#, r#"{"weather":["rain"]}"#);
    assert_ne!(later, line);
    assert_eq!(serde_json::from_str::<Details>(&later).expect("later details"), plain);
}

/// Break: take a task left out for none, and an item stands without its task by mistake.
#[test]
fn an_item_of_no_task_says_so() {
    let mut whole = draft(&["yes: it goes live", "no: it waits"]);
    whole.task = Some(Belongs::None);
    let details = whole.clone().over(None, &say("yes")).expect("whole details");
    assert_eq!(details.task, None);
    assert!(!serde_json::to_string(&details).expect("JSON").contains("task"));
    whole.task = None;
    assert_eq!(
        whole.clone().over(None, &say("yes")),
        Err(DraftError::Missing(vec!["--task"]))
    );
    assert_eq!(whole.over(Some(&details), &say("yes")), Ok(details));
}

/// The page that draws an item reads these names. Break: rename a field.
#[test]
fn whole_details_keep_their_names_on_the_wire() {
    let mut given = draft(&["yes: it goes live", "no: it waits"]);
    given.holds = Some(
        ["ada", "T-0001/Menu", "34"]
            .map(|hold| hold.parse().expect("a hold"))
            .into(),
    );
    let details = given.over(None, &say("yes")).expect("whole details");
    let wire = concat!(
        r#"{"task":"T-0001","step":"Drawn.","why":"The printer waits.","act":["Press it."],"because":"It is cheaper.","#,
        r#""choices":[{"say":"yes","then":"it goes live"},{"say":"no","then":"it waits"}],"takes":"one press","#,
        r#""by":"no hurry","undo":"Until it prints.","holds":[{"member":"ada"},{"row":{"task":"T-0001","row":"Menu"}},{"wait":34}]}"#
    );
    assert_eq!(serde_json::to_string(&details).expect("JSON"), wire);
    assert_eq!(serde_json::from_str::<Details>(wire).expect("details"), details);
}

/// Breaks: compare the words as they stand; take any words that begin with the answer.
#[test]
fn typed_words_give_an_answer_despite_a_capital_and_a_full_stop() {
    let yes = say("yes");
    for typed in ["yes", " Yes. ", "YES"] {
        assert!(yes.is_given_by(typed), "{typed}");
    }
    for typed in ["", "yes?", "yes, but when?", "yesterday"] {
        assert!(!yes.is_given_by(typed), "{typed}");
    }
}
