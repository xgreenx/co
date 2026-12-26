//! The judges' side of a round: what a judge is asked, and how its reply reads.

use std::path::PathBuf;

use co_research::{
    AnswerMark,
    Case,
    Design,
    JudgeAsk,
    KeyMark,
};

fn case(design: Design) -> Case {
    Case {
        name: "wallet".parse().expect("a name"),
        goals: "Each platform signs for itself.".to_owned(),
        accepted: "A session key per app.".to_owned(),
        design,
        code: PathBuf::from("code"),
        decides: false,
    }
}

/// A judge reads the case's goals, what was accepted, the key and the answer. Breaks: leave the key or what was accepted
/// out; or ask a good case for a key.
#[test]
fn a_judge_is_asked_the_case_and_the_answer_alone() {
    let better = case(Design::Better("Hit: policies stored once.".to_owned()));
    let asked = JudgeAsk {
        case: &better,
        answer: "Store each policy once.",
    }
    .text();
    for part in [
        "Each platform signs for itself.",
        "A session key per app.",
        "Hit: policies stored once.",
        "Store each policy once.",
        "Score only what the answer proposes",
    ] {
        assert!(asked.contains(part), "{part}: {asked}");
    }
    let good = case(Design::Good);
    let asked = JudgeAsk {
        case: &good,
        answer: "Leave it.",
    }
    .text();
    assert!(asked.contains("right as it is"), "{asked}");
    assert!(!asked.contains("What counts as a hit"), "{asked}");
}

/// A judge's reply is the one JSON object in it, a fence around it or not. Breaks: read the fence as the object; or take a
/// reply without a mark.
#[test]
fn a_judge_s_reply_reads_with_or_without_a_fence() {
    let object = r#"{"mark": "half", "false_alarms": ["a rebuild of the factory, factory.sol:12"], "quotes": ["Store each policy once."]}"#;
    let judged = AnswerMark {
        mark: KeyMark::Half,
        false_alarms: vec!["a rebuild of the factory, factory.sol:12".to_owned()],
        quotes: vec!["Store each policy once.".to_owned()],
    };
    assert_eq!(AnswerMark::of_reply(object).expect("a word"), judged);
    let fenced = format!("```json\n{object}\n```");
    assert_eq!(AnswerMark::of_reply(&fenced).expect("a word"), judged);
    assert!(AnswerMark::of_reply(r#"{"false_alarms": [], "quotes": []}"#).is_err());
    assert!(AnswerMark::of_reply("It is a hit.").is_err());
}
