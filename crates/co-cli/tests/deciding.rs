//! The owner's answers in the ledger of the company's store: each stands there once, for the row that asked.

use std::sync::Arc;

use co_cli::cmd::daemon::deciding::LedgerDecides;
use co_core::{Build, Config, DecisionId, Way};
use co_fixtures::tasks::{TaskFolder, session};
use co_ledger::decisions::{LOG, Ledger, Level};
use co_messages::button::Mark;
use co_messages::msg::question::{Decides as _, OwnersAnswer};
use co_messages::question::About;
use co_messages::word::{Said, Word};

const PLAN: &str = "| task | owner | state |\n|---|---|---|\n| Menu the menu | dev-1 | open |\n";

/// The word `n` of the owner's, an answer in words of its own.
fn answer(n: u32) -> Said {
    let text = "Only the drinks.\nThe rest waits.".to_owned();
    Said {
        id: format!("W-{n:04}").parse().expect("a word's id"),
        form: format!("{n:032x}").parse().expect("a form's number"),
        at: "2026-12-18T12:00:00+00:00".parse().expect("a moment"),
        browser: "this Mac, Safari".to_owned(),
        way: Way::Inside,
        sentence: "Item 1, “Does the menu go live?”: Only the drinks. The rest waits.".to_owned(),
        word: Some(Word::Answer {
            item: 1,
            mark: Mark::of(&"the item").expect("a mark"),
            text,
        }),
        files: Vec::new(),
    }
}

/// Breaks: add a decision with each call; cut the owner's words; let one of a row hold for its whole task; refuse the
/// answer to a row that left the plan.
#[test]
fn an_answer_is_one_decision_however_often_it_is_recorded() {
    let folder = TaskFolder::open();
    let task = folder.create("The menu", &session("local_manager"));
    std::fs::write(folder.root().join(&task.id).join("plan.md"), PLAN).expect("a plan");
    let build = Build::compiled();
    let decides = LedgerDecides {
        store: Arc::clone(folder.shared()),
        config: Config::load(&build).expect("the settings"),
        build,
    };
    let decide = |said: &Said, row: &str| {
        let about: About = format!("{}/{row}", task.id).parse().expect("a row");
        let settles = "Only the drinks go live.";
        let answer = OwnersAnswer {
            about: &about,
            settles,
            said,
        };
        decides.decide(&answer).expect("it is recorded")
    };
    let first = decide(&answer(1), "Menu");
    assert_eq!(decide(&answer(1), "Menu"), first);
    let second = decide(&answer(2), "Gone");
    assert_ne!(second, first);

    let log = folder.shared().read_log(LOG.folder).expect("the log");
    let ledger: Ledger = log.parse().expect("a ledger");
    let rows = |id: DecisionId| {
        let decision = ledger.recorded(id).expect("it stands");
        assert_eq!(decision.words, "Only the drinks.\nThe rest waits.");
        match &decision.reach.as_ref().expect("a reach").level() {
            Level::Task { rows, .. } => rows.iter().map(ToString::to_string).collect::<Vec<_>>(),
            other => panic!("it holds for the task alone: {other:?}"),
        }
    };
    assert_eq!(rows(first), ["Menu"]);
    assert!(rows(second).is_empty());
    assert_eq!(ledger.recorded(DecisionId::after(2)), None);
    assert!(folder.file(&task.id, "decisions.md").contains(&first.to_string()));
}
