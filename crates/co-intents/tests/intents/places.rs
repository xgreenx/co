//! Which places a check is about, and what is asked of ways out and branches.

use super::{
    Says::{
        Holds,
        Not,
        Open,
    },
    run,
    run_within,
    says,
    told,
};
use co_intents::{
    Bound,
    Outcome,
    Shown,
    Truth,
};
use std::time::Duration;

/// A call by the trait may be of this function, and who is handed it gives the arguments.
#[test]
fn a_function_is_called_by_its_trait_and_handed_on() {
    assert_eq!(
        says("find call of Mail::send\nmust arg 2 from call of other_path"),
        told([
            ("itself", Not),
            ("by_trait", Open),
            ("handed", Holds),
            ("handed", Open),
        ])
    );
}

#[test]
fn a_match_names_each_variant() {
    assert_eq!(
        says("find match on Kind\nmust names every case"),
        told([("names_one", Not), ("names_all", Holds)])
    );
}

/// The `?` of the write itself is the other case of its answer.
#[test]
fn nothing_fails_once_the_write_is_done() {
    assert_eq!(
        says(
            "find way out of land\nwhere after call of Store::write gave Ok\nmust not an error"
        ),
        told([("land", Not), ("land", Holds)])
    );
}

/// What an async function sets is a future; its ways out are those of that one.
#[test]
fn the_ways_out_of_an_async_function_are_told() {
    for (must, first, last) in [("an error", Holds, Not), ("not an error", Not, Holds)] {
        assert_eq!(
            says(&format!("find way out of lands\nmust {must}")),
            told([("lands", first), ("lands", last)])
        );
    }
}

#[test]
fn a_failure_ends_a_loop() {
    assert_eq!(
        says("find way out of each\nwhere in a loop\nmust not an error"),
        told([("each", Not), ("each", Not), ("each", Holds)])
    );
}

/// `parse` runs `Word::from_str`, which writes as well, and nothing tells from where.
#[test]
fn an_answer_says_what_it_read_and_what_it_left_out() {
    let answer = run(
        "check writes\nfind call of Store::write\nwhere in from_path\n\
                      must arg path from call of Home::path",
    )
    .expect("an answer");
    let shown = Shown {
        yes: true,
        ..Shown::default()
    };
    assert_eq!(
        answer.told(shown).to_string(),
        "check writes\n\
         \x20 Store::write: cases::Store::write\n\
         \x20 from_path: cases::writes::from_path\n\
         \x20 Home::path: cases::Home::path\n\
         \x20 yes         cases.rs:44  writes::from_path\n\
         \x20 1 more: not known whether they are meant: Word::from_str is a trait's function, which other code runs\n\
         \x20 1 more: not known whether they are meant: only what Box::write_to itself leads to runs it\n\
         \x20 0 no, 1 yes, 2 can't tell; 225 of 228 places are not meant\n\
         \x20 read: 1 crates\n\
         \x20 not read: for tests, measurements or examples (1 file); needs #[cfg(windows)] (1 file); \
         a macro's call with a `cfg`, not looked into (1 file)\n"
    );
}

#[test]
fn a_check_about_no_place_says_so() {
    let answer = run("check none\nfind make of Record\nwhere in act\n\
                      must after call of checked")
    .expect("an answer");
    assert!(
        answer
            .to_string()
            .contains("\n  nothing is meant: `where` leaves out all places\n"),
        "it says: {answer}"
    );
}

/// What a check has not reached at its end is not known, whether it asks for a value or for what ran before.
#[test]
fn a_check_ends_at_its_bound() {
    let of_steps = Bound {
        steps: 1,
        ..Bound::default()
    };
    let of_time = Bound {
        time: Duration::ZERO,
        ..Bound::default()
    };
    let value = "find call of Store::write\nwhere in from_path\n\
                 must arg path from call of Home::path";
    let order = "find call of act\nwhere in behind\nmust after call of checked";
    for (lines, bound, finished) in [
        (value, of_steps, true),
        (order, of_steps, true),
        (value, of_time, false),
        (order, of_time, false),
    ] {
        let check = format!("check it\n{lines}");
        let held = run(&check).expect("an answer");
        assert_eq!((held.places.len(), held.finished), (1, true), "{held}");
        assert_eq!(held.places[0].truth, Truth::Holds, "{held}");
        let ended = run_within(&check, bound).expect("an answer");
        let (yes, no, open) = ended.counted();
        assert_eq!((yes, no, ended.finished), (0, 0, finished), "{ended}");
        assert!(open > 0, "{ended}");
        assert!(ended.to_string().contains("ended at its bound"), "{ended}");
    }
}

/// `parse` runs `from_str` in code that was not read: the direct call is not the only one.
#[test]
fn a_function_that_others_run_by_its_trait_says_so() {
    let answer = run("check it\nfind call of Word::from_str\nmust in directly")
        .expect("an answer");
    assert_eq!(answer.counted(), (1, 0, 0), "{answer}");
    assert_eq!(answer.elsewhere.len(), 1, "{answer}");
    assert!(
        answer.to_string().contains("code that was not read runs "),
        "{answer}"
    );
}

/// Breaks: say that a place is meant where that is not known; or leave out one that is meant on some ways.
#[test]
fn a_check_without_a_requirement_lists_its_places() {
    assert_eq!(
        says("find call of Mail::send"),
        told([
            ("itself", Holds),
            ("by_trait", Open),
            ("handed", Holds),
            ("handed", Holds),
        ])
    );
    let answer = run("check it\nfind call of Store::write\nwhere in from_path")
        .expect("an answer");
    assert_eq!(answer.outcome(), Outcome::Yes);
    let line = |_: &str, line| Some(format!("    line {line}\n"));
    let text = answer.told_with(Shown::default(), &line).to_string();
    for said in [
        "  place       cases.rs:44  writes::from_path\n    line 44\n",
        "  1 place, 2 can't tell; 225 of 228 places are not meant\n",
    ] {
        assert!(text.contains(said), "{text}");
    }
    let none = run("check it\nfind make of Record\nwhere in act").expect("an answer");
    assert_eq!((none.outcome(), none.counted()), (Outcome::Open, (0, 0, 0)));
}
