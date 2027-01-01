//! `page.gripes`: what it says of each gripe, and what it keeps off the page.

use std::{
    slice,
    sync::Arc,
};

use co_core::{
    Approvals,
    Build,
    Config,
    daemon::Serves as _,
};
use co_ledger::{
    Signature,
    gripes::{
        End,
        GripeId,
        Gripes,
        Mend,
        Minutes,
        Named,
        Naming,
        Which,
    },
};
use co_page::gripes::{
    GripeList,
    ShownGripe,
    Stands,
};
use co_store::store::StoreError;

use crate::{
    day::{
        HIDDEN,
        Page,
        at,
        created,
    },
    tasks::plan,
};

impl Page {
    /// `by` names `text`, which cost them `minutes`, at work on `row`; its id.
    fn griped(&self, by: &str, text: &str, minutes: u32, row: Option<&str>) -> GripeId {
        let naming = Naming {
            at: at(1),
            by: by.to_owned(),
            row: row.map(|row| row.parse().expect("a row")),
            text: text.to_owned(),
            minutes: Some(Minutes(minutes)).filter(|minutes| minutes.0 > 0),
            counts: None,
        };
        let (store, approvals) = (self.store(), Page::approvals());
        let known = Gripes::of(&**store.reading()).expect("the gripes");
        let same = known
            .by_cost()
            .into_iter()
            .find(|gripe| gripe.text() == text);
        let which = same.map_or(Which::New, |gripe| Which::Same(gripe.id));
        let named = known
            .name(which, naming, &approvals, |_| Ok(Mend::Waits))
            .expect("a gripe");
        let Named::Recorded { gripe, line } = named else {
            panic!("it is said which one it is")
        };
        let written: Result<(), StoreError> =
            store.write(|write| write.add_rows(slice::from_ref(&line), "gripe"));
        written.expect("a line");
        gripe.id
    }

    /// The manager ends the gripe `id` by `end`.
    fn ends(&self, id: GripeId, end: End) {
        let (store, by) = (
            self.store(),
            Signature {
                by: "manager",
                at: at(2),
            },
        );
        let known = Gripes::of(&**store.reading()).expect("the gripes");
        let (_, line) = known.end(id, end, by, &Page::approvals()).expect("an end");
        let written: Result<(), StoreError> =
            store.write(|write| write.add_rows(slice::from_ref(&line), "gripe ended"));
        written.expect("a line");
    }

    fn approvals() -> Approvals {
        Config::load(&Build::compiled())
            .expect("the settings")
            .approvals
    }

    fn gripes(&self) -> Vec<ShownGripe> {
        let list = GripeList {
            store: Arc::clone(self.store().reading()),
            staff: Arc::clone(&self.days.staff),
            screens: Arc::clone(&self.days.screens),
        };
        list.serve(()).expect("an answer").gripes
    }
}

fn company() -> Page {
    let page = Page::open();
    page.hire("local_dev", "dev-1");
    page.write(
        "T-0001",
        "plan.md",
        &plan(&["Cart | dev-1 | open", "Till | dev-1 | done"]),
    );
    page
}

/// Breaks: list them as they were named; count a member twice; or add up the time of one naming alone.
#[test]
fn the_dearest_gripe_stands_first_with_its_words_and_who_named_it() {
    let page = company();
    page.griped("dev-1", "The till jams", 0, None);
    page.griped("dev-1", "The bell rings by night", 20, Some("T-0001/Cart"));
    page.griped("dev-1", "The bell rings by night", 25, None);
    let gripes = page.gripes();
    let said = gripes.iter().map(|gripe| {
        let by: Vec<String> = gripe.by.iter().map(ToString::to_string).collect();
        (gripe.text.as_str(), gripe.times, by, gripe.lost.0)
    });
    let dev = || vec!["dev-1".to_owned()];
    assert_eq!(
        said.collect::<Vec<_>>(),
        [
            ("The bell rings by night", 2, dev(), 45),
            ("The till jams", 1, dev(), 0)
        ]
    );
    assert_eq!(gripes[0].since, at(1));
}

/// Break: take a row that is done for one that still mends it, or leave out those that are over.
#[test]
fn a_gripe_says_what_becomes_of_it() {
    let page = company();
    let ended = |text: &str, end: Option<End>| {
        let id = page.griped("dev-1", text, 0, None);
        if let Some(end) = end {
            page.ends(id, end);
        }
    };
    let row = |row: &str| End::Subtask {
        subtask: format!("T-0001/{row}").parse().expect("a row"),
    };
    let no = End::No {
        reason: "it is meant so".to_owned(),
    };
    let decision = "P-0003".parse().expect("a decision");
    ended("The till jams", None);
    ended("The bell rings by night", Some(row("Cart")));
    ended("The shelf leans", Some(row("Till")));
    ended("The door is locked", Some(End::Decision { decision }));
    ended("The sign is red", Some(no));
    let stands: Vec<Stands> = page
        .gripes()
        .into_iter()
        .map(|gripe| gripe.stands)
        .collect();
    let [
        Stands::Open,
        Stands::Mending { task, row },
        Stands::Mended { row: done, .. },
        decided,
        Stands::No { reason },
    ] = stands.as_slice()
    else {
        panic!("{stands:?}")
    };
    assert_eq!(
        (task.as_str(), row.as_str(), done.as_str()),
        ("T-0001", "Cart", "Till")
    );
    assert_eq!(*decided, Stands::Decided { decision });
    assert_eq!(reason.as_str(), "it is meant so");
}

/// Breaks: judge the words shown alone, and a later naming, the row it was met in or the row that mends it gives away
/// what the page never shows.
#[test]
fn a_gripe_that_names_what_the_page_never_shows_is_missing() {
    let page = company();
    page.log("T-0004", 0, "local_manager", created());
    page.griped("dev-1", "The till jams", 0, None);
    page.griped("dev-1", &format!("Nobody reads {HIDDEN}"), 5, None);
    page.griped("dev-1", "The shelf leans", 5, Some("T-0008/Shelf"));
    page.griped("dev-1", "The lamp blinks", 5, Some("T-0004/Prices"));
    page.griped("dev-1", "The roof drips", 5, Some("T-0009/Roof"));
    let id = page.griped("dev-1", "The bell rings by night", 5, None);
    page.write("T-0008", "plan.md", &plan(&["Bell | dev-1 | open"]));
    page.ends(
        id,
        End::Subtask {
            subtask: "T-0008/Bell".parse().expect("a row"),
        },
    );
    let gripes = page.gripes();
    let said: Vec<&str> = gripes.iter().map(|gripe| gripe.text.as_str()).collect();
    assert_eq!(said, ["The till jams"]);
}

/// Break: judge the words, the row that mends it and the reason of a no each alone, and a hidden row named by its task in
/// one and its id in another goes out.
#[test]
fn a_gripe_that_names_a_hidden_row_across_its_fields_is_missing() {
    let page = company();
    page.log("T-0004", 0, "local_manager", created());
    page.write("T-0004", "plan.md", &plan(&["Cart | dev-1 | open"]));
    let mended = page.griped("dev-1", "Prices takes a day to load", 5, None);
    page.ends(
        mended,
        End::Subtask {
            subtask: "T-0004/Cart".parse().expect("a row"),
        },
    );
    let reasoned = page.griped("dev-1", "The lamp of T-0004 blinks", 4, None);
    page.ends(
        reasoned,
        End::No {
            reason: "it goes with Prices".to_owned(),
        },
    );
    let shown = page.gripes();
    assert!(shown.is_empty(), "{shown:#?}");
}
