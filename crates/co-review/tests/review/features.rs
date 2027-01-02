//! `co plan <task> spec.md`: the features of a task, and the names its rows give them.

use std::{
    collections::BTreeSet,
    fs,
};

use co_core::Body;
use co_ledger::decisions::Says;
use co_review::{
    new_features::NewFeatures,
    plan::{
        HandFile,
        Rewrite,
    },
    split::{
        SplitAnswer,
        UNREAD,
    },
    worded::WordAnswer,
};
use co_store::{
    steps::RowSteps,
    task::{
        Step,
        Tasks as _,
    },
};

use crate::fixture::{
    Desk,
    Outcome,
    Refused as _,
};

const SPEC: &str = "## Chat\n\n| name | feature | state |\n|---|---|---|\n| Talk | A task has a chat. | |\n\
                    | Files | Pictures open in it. | |\n";

/// A plan of one row that serves `feature`.
fn plan(feature: &str) -> String {
    format!(
        "| task | owner | after | points | feature | state |\n|---|---|---|---|---|---|\n\
         | Cart | free (developer) | any | 1 | {feature} | open |\n"
    )
}

impl Desk {
    /// The features each `feature-said` of the task names, in the log's order.
    fn features_said(&self) -> Outcome<Vec<BTreeSet<String>>> {
        let task = self.store().load(&self.task)?;
        let named = task.events.iter().filter_map(|event| match &event.body {
            Body::FeatureSaid(said) => Some(said.names.clone()),
            _ => None,
        });
        Ok(named.collect())
    }
}

/// Break: record a new line or a sentence called the same, or none that changed.
#[test]
fn a_sentence_that_asks_for_something_else_is_on_record() -> Outcome {
    let desk = Desk::open()?;
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Spec, SPEC, None))?;
    assert!(desk.features_said()?.is_empty());
    let anew = SPEC
        .replace("a chat", "its own chat")
        .replace("open in it", "open there");
    let same = ["Files".to_owned()];
    let rewrite = Rewrite {
        same: &same,
        ..desk.rewrite(HandFile::Spec, &anew, Some(SPEC))
    };

    desk.co("team-lead").plan(&rewrite)?;

    assert_eq!(desk.features_said()?, [BTreeSet::from(["Talk".to_owned()])]);
    assert_eq!(
        desk.co("team-lead").plan(&rewrite.again(&anew)).refused(),
        "`--same Files`: this text does not change that feature's sentence."
    );
    Ok(())
}

/// A rewrite sent a second time.
trait Again<'a> {
    /// The same, built from `held`, the text it wrote.
    fn again(&self, held: &'a str) -> Rewrite<'a>;
}

impl<'a> Again<'a> for Rewrite<'a> {
    fn again(&self, held: &'a str) -> Rewrite<'a> {
        Rewrite {
            base: Some(held),
            ..*self
        }
    }
}

/// Break: take a row's word for a feature, or let a line go that an open row names.
#[test]
fn a_row_names_a_feature_that_stands_and_keeps_its_line() -> Outcome {
    let desk = Desk::open()?;
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Spec, SPEC, None))?;
    let unknown =
        desk.co("team-lead")
            .plan(&desk.rewrite(HandFile::Plan, &plan("Talks"), None));
    let unknown = unknown.refused();
    assert!(
        unknown.starts_with(
            "a row serves a feature that no spec.md has: Cart names `Talks`."
        ),
        "{unknown}"
    );
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, &plan("Talk"), None))?;
    let less = SPEC.replace("| Talk | A task has a chat. | |\n", "");

    let gone = desk
        .co("team-lead")
        .plan(&desk.rewrite(HandFile::Spec, &less, None))
        .refused();

    assert!(
        gone.contains(&format!("`Talk` by {} Cart", desk.task)),
        "{gone}"
    );
    assert_eq!(desk.file("spec.md"), SPEC);
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, &plan("–"), None))?;
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Spec, &less, None))?;
    Ok(())
}

/// Break: write a file whose features cannot be read.
#[test]
fn a_feature_file_that_cannot_be_read_is_refused() -> Outcome {
    let desk = Desk::open()?;
    for (text, why) in [
        (
            SPEC.replace("| Files |", "| Talk |"),
            "two features are named `Talk`.",
        ),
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

/// New features of the task `id`: one for each way a feature gets its row.
fn new_features(id: &str) -> String {
    format!(
        r#"
task = "{id}"

[[feature]]
area = "Chat"
name = "Search"
feature = "A chat is searched by its words."
row = {{ word = "Find", text = "words are found. In every chat", owner = "free (developer)", files = "page/", after = "any", points = 3, steps = ["read them", "find them", "see one found"] }}

[[feature]]
area = "Mail"
name = "Notice"
feature = "He gets a mail for each answer."
row = "Cart"

[[feature]]
name = "Talk"
feature = "Each task has its own chat."
row = "Find"
"#
    )
}

/// Break: leave out the line, the row, its steps or the record of a changed sentence, or let a standing row keep its cell.
#[test]
fn a_new_feature_gets_its_line_and_the_row_that_builds_it() -> Outcome {
    let desk = Desk::open()?;
    let held = plan("Files");
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Spec, SPEC, None))?;
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, &held, None))?;
    let new: NewFeatures = new_features(&desk.task).parse()?;

    desk.co("team-lead").plan_features(
        &desk.task.parse()?,
        &new,
        SplitAnswer::Missing,
        WordAnswer::Missing,
    )?;

    let spec = SPEC
        .replace("A task has a chat.", "Each task has its own chat.")
        .replace(
            "| Files | Pictures open in it. | |\n",
            "| Files | Pictures open in it. | |\n| Search | A chat is searched by its words. |  |\n",
        );
    let mail = "\n## Mail\n\n| name | feature | state |\n|---|---|---|\n| Notice | He gets a mail for each answer. |  |\n";
    assert_eq!(desk.file("spec.md"), format!("{spec}{mail}"));
    let rows = held.replace("| Files | open |", "| Files, Notice | open |");
    let table = "\n## Rows\n\n| task | owner | files | after | points | feature | state |\n|---|---|---|---|---|---|---|\n\
                 | **Find: words are found**. In every chat | free (developer) | page/ | any | 3 | Search, Talk | open |\n";
    assert_eq!(desk.file("plan.md"), format!("{rows}{table}"));
    assert_eq!(desk.features_said()?, [BTreeSet::from(["Talk".to_owned()])]);
    let steps = RowSteps::of(desk.store().reading().as_ref(), &desk.task)?;
    assert_eq!(
        steps.of_row("Find").map(ToString::to_string).as_deref(),
        Some("0 of 3")
    );
    Ok(())
}

/// Break: write the features before their rows are judged, or take a file that says not whose work they are.
#[test]
fn a_feature_without_its_work_writes_nothing() -> Outcome {
    let desk = Desk::open()?;
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Spec, SPEC, None))?;
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, &plan("Files"), None))?;
    let file = new_features(&desk.task);
    let own = format!("task = \"{}\"\n", desk.task);
    let new_task = "task = { title = \"Mail\", repos = [\"acme/shop\"], goal = \"Mail for the shop.\" }\n";
    let points = "points = 3,";
    for (was, now, why) in [
        (own.as_str(), "", "missing field `task`"),
        (
            "name = \"Notice\"",
            "name = \"Talk\"",
            "names the feature `Talk` twice",
        ),
        (
            "word = \"Find\"",
            "word = \"Find it\"",
            "a row is called by one word, not `Find it`",
        ),
        (
            "area = \"Mail\"",
            "area = \"Mail\\n# Else\"",
            "a heading of one line",
        ),
        ("row = \"Cart\"\n", "", "missing field `row`"),
        (
            points,
            "points = 4,",
            "`row` is the word of an open row, or a new row's",
        ),
        (
            own.as_str(),
            "task = \"T-0999\"\n",
            "the file names another task than",
        ),
        (own.as_str(), new_task, "the file names another task than"),
        (
            "row = \"Cart\"",
            "row = \"Card\"",
            "the plan has no open row `Card`",
        ),
        (
            "word = \"Find\"",
            "word = \"Cart\"",
            "the plan has an open row `Cart`",
        ),
        ("\"find them\", ", "", "2 steps for "),
        (
            "area = \"Mail\"\n",
            "",
            "`Notice` is a new feature: name its `area`",
        ),
        (
            "area = \"Chat\"\nname = \"Search\"",
            "area = \"Mail\"\nname = \"Files\"",
            "`Files` stands under `Chat`",
        ),
    ] {
        let text = file.replacen(was, now, 1);
        assert_ne!(text, file, "{was}");
        let refused = match text.parse::<NewFeatures>() {
            Ok(new) => desk
                .co("team-lead")
                .plan_features(
                    &desk.task.parse()?,
                    &new,
                    SplitAnswer::Missing,
                    WordAnswer::Missing,
                )
                .refused(),
            Err(refusal) => refusal.to_string(),
        };
        assert!(refused.contains(why), "{refused}");
        assert_eq!(desk.file("spec.md"), SPEC);
        assert_eq!(desk.file("plan.md"), plan("Files"));
    }
    let new: NewFeatures = file.parse()?;
    desk.co("manager")
        .step(&desk.task, Step::Done, "stopped: a trial")?;
    let refused = desk
        .co("team-lead")
        .plan_features(
            &desk.task.parse()?,
            &new,
            SplitAnswer::Missing,
            WordAnswer::Missing,
        )
        .refused();
    assert!(
        refused.contains("is closed, so nobody would build it there"),
        "{refused}"
    );
    Ok(())
}

/// Breaks: refuse the owner's words for want of an answer; ask of the plan's next write nothing, or go on asking of rows
/// that closed; or take the words of the answer before the owner's for a new one.
#[test]
fn rows_that_a_decision_opened_are_answered_for_at_the_plan_s_next_write() -> Outcome {
    let desk = Desk::open()?.asking_split();
    let id = desk.task.parse()?;
    let held = plan("Files");
    let answer =
        SplitAnswer::Given("first = \"Cart\"\nbeside = \"nothing\"\ntests = \"dev-1\"");
    let plans = |held: &str, text: &str, split: SplitAnswer<'_>| {
        desk.co("team-lead").plan(&Rewrite {
            split,
            ..desk.rewrite(HandFile::Plan, text, Some(held))
        })
    };
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Spec, SPEC, None))?;
    desk.co("team-lead").plan(&Rewrite {
        split: answer,
        ..desk.rewrite(HandFile::Plan, &held, None)
    })?;
    let new: NewFeatures = new_features(&desk.task).parse()?;

    let written = desk.co("team-lead").plan_features(
        &id,
        &new,
        SplitAnswer::Owed,
        WordAnswer::Missing,
    )?;

    let opened = written.last().ok_or("the plan")?;
    assert_eq!(opened.owes, ["Find"]);
    let held = &opened.after;
    let words = held.replace("words are found", "each word is found");
    for (split, why) in [
        (SplitAnswer::Missing, "nothing is written yet."),
        (answer, "the answer on the split repeats the last one"),
    ] {
        let refused = plans(held, &words, split).refused();
        assert!(
            refused.starts_with(why) && refused.contains("anew: Find."),
            "{refused}"
        );
    }
    let line = held
        .lines()
        .find(|line| line.contains("words are found"))
        .ok_or("the row")?;
    let closed = held.replace(line, &line.replace("| open |", "| dropped |"));
    assert!(plans(held, &closed, SplitAnswer::Missing)?.owes.is_empty());
    Ok(())
}

/// Break: give the reason why the counts do not read in place of the question, and a planner cannot tell what to answer.
#[test]
fn the_question_on_a_split_stands_where_nobody_tells_the_questions_that_rows_wait_for()
-> Outcome {
    let desk = Desk::open()?.asking_split();
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Spec, SPEC, None))?;
    let waits = plan("Files").replace("| any |", "| Q-0001 |");
    fs::write(desk.path("plan.md"), &waits)?;
    desk.questions.0.replace(None);
    let more = waits.replace("| 1 |", "| 2 |");

    let refused =
        desk.co("team-lead")
            .plan(&desk.rewrite(HandFile::Plan, &more, Some(&waits)));

    let refused = refused.refused();
    assert!(
        refused.contains(UNREAD) && refused.contains("--split-file"),
        "{refused}"
    );
    Ok(())
}

/// The rows were added by hand, and `co plan` is handed the text that the file holds already. Break: let one of these checks compare
/// with the file, and what no write of `co plan` could add counts as written.
#[test]
fn a_row_added_by_hand_meets_each_check_of_its_cells() -> Outcome {
    let desk = Desk::committed()?;
    let writes = |file: HandFile, text: &str| {
        desk.co("manager").plan(&desk.rewrite(file, text, None))
    };
    writes(HandFile::Spec, SPEC)?;
    let row = |id: &str, owner: &str, feature: &str, shares: &str| {
        format!("| {id} | {owner} | any | 1 | {feature} | {shares} | open |\n")
    };
    let free = "free (developer)";
    let held = format!(
        "| task | owner | after | points | feature | shares | state |\n|---|---|---|---|---|---|---|\n{}",
        row("Cart", free, "Talk", "–")
    );
    writes(HandFile::Plan, &held)?;
    for (added, why) in [
        (
            row("Tray", free, "Talks", "–"),
            "a feature that no spec.md has",
        ),
        (
            row("Tray", free, "Talk", "Nowhere: the tray"),
            "which no plan has",
        ),
        (
            row("Tray", "free (developer) after lunch", "Talk", "–"),
            "holds more than `free (<role>)`",
        ),
    ] {
        let edited = format!("{held}{added}");
        fs::write(desk.path("plan.md"), &edited)?;
        let refused = writes(HandFile::Plan, &edited).refused();
        assert!(refused.contains(why), "{refused}");
        assert!(refused.contains(PAST), "{refused}");
        assert_eq!(desk.planned()?, held);
    }
    Ok(())
}

/// What a refusal says of the row `Tray` that was added by hand.
const PAST: &str =
    "edited past `co plan`, and this write is judged for that too: rows Tray.";

/// Break: refuse a row for the cells of one that was added by hand, or for a table that lost its rule so, without a word of that.
#[test]
fn a_plan_that_a_hand_edit_put_out_of_shape_is_refused_with_that() -> Outcome {
    let desk = Desk::committed()?;
    let writes = |text: &str| {
        desk.co("manager")
            .plan(&desk.rewrite(HandFile::Plan, text, None))
    };
    let head = "| row | owner | points | state |\n|---|---|---|---|\n";
    let held = format!("{head}| Cart | free (developer) | 1 | open |\n");
    writes(&held)?;
    for (edited, why) in [
        (
            format!("{held}| Tray | free (developer) | 1 | a | open |\n"),
            "cells differ from its header's",
        ),
        (
            held.replace("|---|---|---|---|\n", ""),
            "an owner table reads as text",
        ),
    ] {
        fs::write(desk.path("plan.md"), &edited)?;
        let refused = writes(&edited.replace("| 1 | open", "| 2 | open")).refused();
        assert!(refused.contains(why), "{refused}");
        assert!(refused.contains("edited past `co plan`"), "{refused}");
    }
    Ok(())
}

/// Break: ask why the split stands, or what a near row is, without a word of the row that was added by hand.
#[test]
fn a_question_on_the_split_names_a_row_that_was_added_by_hand() -> Outcome {
    let desk = Desk::committed()?.asking_split();
    let writes = |file: HandFile, text: &str, split: SplitAnswer<'_>| {
        desk.co("manager").plan(&Rewrite {
            split,
            ..desk.rewrite(file, text, None)
        })
    };
    writes(HandFile::Spec, SPEC, SplitAnswer::Missing)?;
    let held = plan("Talk").replace("| Cart |", "| Cart: the oven bakes bread, cakes and pastry before the shop opens in the morning |");
    let first = "first = \"Cart\"\nbeside = \"nothing\"\ntests = \"dev-1\"";
    writes(HandFile::Plan, &held, SplitAnswer::Given(first))?;
    let row = "| Tray: the oven bakes bread, cakes and pastry before the shop opens in the morning | free (developer) | any | 1 | Talk | open |\n";
    let edited = format!("{held}{row}");
    fs::write(desk.path("plan.md"), &edited)?;
    let silent = first.replace("nothing", "Tray");
    for (split, why) in [
        (SplitAnswer::Missing, "nothing is written yet."),
        (SplitAnswer::Given(&silent), "says nothing under `near`"),
    ] {
        let refused = writes(HandFile::Plan, &edited, split).refused();
        assert!(refused.contains(why), "{refused}");
        assert!(refused.contains(PAST), "{refused}");
    }
    Ok(())
}

/// Break: refuse a member at work a piece that they were given by hand, without a word of that.
#[test]
fn a_piece_given_by_hand_to_a_member_at_work_is_named() -> Outcome {
    let desk = Desk::committed()?;
    desk.hire("dev-9", "developer", "claude")?;
    let writes = |text: &str| {
        desk.co("manager")
            .plan(&desk.rewrite(HandFile::Plan, text, None))
    };
    let head = "| row | owner | points | state |\n|---|---|---|---|\n";
    writes(&format!("{head}| Cart | free (developer) | 1 | open |\n"))?;
    desk.co("dev-9").take(desk.id(), "Cart")?;
    let edited = format!("{}| Tray | dev-9 | 1 | open |\n", desk.file("plan.md"));
    fs::write(desk.path("plan.md"), &edited)?;
    let refused = writes(&edited).refused();
    assert!(refused.contains("Tray to dev-9"), "{refused}");
    assert!(refused.contains(PAST), "{refused}");
    Ok(())
}

/// Breaks: write a file without rows, and drop the word that came with it.
#[test]
fn a_word_on_an_order_goes_with_rows_alone() -> Outcome {
    let desk = Desk::open()?;
    let says = Says {
        otherwise: vec!["nothing".parse()?],
        ..Says::default()
    };
    let refused = desk
        .co("team-lead")
        .plan(&Rewrite {
            word: WordAnswer::Given(&says),
            ..desk.rewrite(HandFile::Spec, SPEC, None)
        })
        .refused();
    assert!(
        refused.contains("no word on an order goes with it"),
        "{refused}"
    );
    Ok(())
}
