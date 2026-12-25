//! `co plan <task> spec.md`: the features of a task, and the names its rows give them.

use std::collections::BTreeSet;

use co_core::Body;
use co_review::plan::{HandFile, Rewrite};
use co_store::task::Tasks as _;

use crate::fixture::{Desk, Outcome, Refused as _};

const SPEC: &str = "## Chat\n\n| name | feature | state |\n|---|---|---|\n| Talk | A task has a chat. | |\n\
                    | Files | Pictures open in it. | |\n";

/// A plan of one row that serves `feature`.
fn plan(feature: &str) -> String {
    format!(
        "| task | owner | after | points | feature | state |\n|---|---|---|---|---|---|\n\
         | Cart | free (developer) | any | 1 | {feature} | open |\n"
    )
}

/// The features each `feature-said` of the task names, in the log's order.
fn said(desk: &Desk) -> Outcome<Vec<BTreeSet<String>>> {
    let task = desk.store().load(&desk.task)?;
    let named = task.events.iter().filter_map(|event| match &event.body {
        Body::FeatureSaid(said) => Some(said.names.clone()),
        _ => None,
    });
    Ok(named.collect())
}

/// Break: record a new line or a sentence called the same, or none that changed.
#[test]
fn a_sentence_that_asks_for_something_else_is_on_record() -> Outcome {
    let desk = Desk::open()?;
    desk.co("team-lead").plan(&desk.rewrite(HandFile::Spec, SPEC, None))?;
    assert!(said(&desk)?.is_empty());
    let anew = SPEC
        .replace("a chat", "its own chat")
        .replace("open in it", "open there");
    let same = ["Files".to_owned()];
    let rewrite = Rewrite {
        same: &same,
        ..desk.rewrite(HandFile::Spec, &anew, Some(SPEC))
    };

    desk.co("team-lead").plan(&rewrite)?;

    assert_eq!(said(&desk)?, [BTreeSet::from(["Talk".to_owned()])]);
    assert_eq!(
        desk.co("team-lead").plan(&rewrite_again(&rewrite, &anew)).refused(),
        "`--same Files`: this text does not change that feature's sentence."
    );
    Ok(())
}

/// `rewrite` built from the text it wrote.
fn rewrite_again<'a>(rewrite: &Rewrite<'a>, held: &'a str) -> Rewrite<'a> {
    Rewrite {
        base: Some(held),
        ..*rewrite
    }
}

/// Break: take a row's word for a feature, or let a line go that an open row names.
#[test]
fn a_row_names_a_feature_that_stands_and_keeps_its_line() -> Outcome {
    let desk = Desk::open()?;
    desk.co("team-lead").plan(&desk.rewrite(HandFile::Spec, SPEC, None))?;
    let unknown = desk
        .co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, &plan("Talks"), None));
    let unknown = unknown.refused();
    assert!(
        unknown.starts_with("a row serves a feature that no spec.md has: Cart names `Talks`."),
        "{unknown}"
    );
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, &plan("Talk"), None))?;
    let less = SPEC.replace("| Talk | A task has a chat. | |\n", "");

    let gone = desk
        .co("team-lead")
        .plan(&desk.rewrite(HandFile::Spec, &less, None))
        .refused();

    assert!(gone.contains(&format!("`Talk` by {} Cart", desk.task)), "{gone}");
    assert_eq!(desk.file("spec.md"), SPEC);
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, &plan("–"), None))?;
    desk.co("team-lead").plan(&desk.rewrite(HandFile::Spec, &less, None))?;
    Ok(())
}

/// Break: write a file whose features cannot be read.
#[test]
fn a_feature_file_that_cannot_be_read_is_refused() -> Outcome {
    let desk = Desk::open()?;
    for (text, why) in [
        (SPEC.replace("| Files |", "| Talk |"), "two features are named `Talk`."),
        (
            SPEC.replace("| Files |", "| My files |"),
            "the name `My files` is not one word of letters, digits and `-`.",
        ),
        (
            SPEC.replace("chat. | |", "chat. | live |"),
            "the state of `Talk` is `live`",
        ),
    ] {
        let refused = desk
            .co("team-lead")
            .plan(&desk.rewrite(HandFile::Spec, &text, None))
            .refused();
        assert!(refused.starts_with(why), "{refused}");
    }
    Ok(())
}
