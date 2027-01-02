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
use co_intents::Bound;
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
        says("find match on Kind\nmust names every variant"),
        told([("names_one", Not), ("names_all", Holds)])
    );
}

/// The `?` of the write itself is no later step.
#[test]
fn nothing_fails_once_the_write_is_done() {
    assert_eq!(
        says(
            "find way out of land\nwhere by ?\nmust not maybe after call of Store::write"
        ),
        told([("land", Holds), ("land", Not)])
    );
}

/// What an async function sets is a future; the ways out of that are others.
#[test]
fn the_ways_out_of_an_async_function_are_not_known() {
    for must in ["by ?", "not by ?"] {
        assert_eq!(
            says(&format!("find way out of lands\nmust {must}")),
            told([("lands", Open)])
        );
    }
}

#[test]
fn a_failure_ends_a_loop() {
    assert_eq!(
        says("find way out of each\nwhere out of a loop\nmust not by ?"),
        told([("each", Not), ("each", Not), ("each", Holds)])
    );
}

#[test]
fn an_answer_says_what_it_read_and_what_it_left_out() {
    let answer = run(
        "check writes\nfind call of Store::write\nwhere in from_path\n\
                      must arg path from call of Home::path",
    )
    .expect("an answer");
    assert_eq!(
        answer.to_string(),
        "check writes\n\
         \x20 read: 1 crates, without tests and without what a `cfg` leaves out\n\
         \x20 Store::write: cases::Store::write\n\
         \x20 from_path: cases::writes::from_path\n\
         \x20 Home::path: cases::Home::path\n\
         \x20 holds          cases.rs:44  in writes::from_path\n\
         \x20 1 hold, 0 do not hold, 0 not known, 47 left out by `where`\n"
    );
}

#[test]
fn a_check_about_no_place_says_so() {
    let answer = run("check none\nfind call of Store::write\nwhere in act\n\
                      must after call of checked")
    .expect("an answer");
    assert!(
        answer.to_string().contains("\n  NO PLACE: "),
        "it says: {answer}"
    );
}

/// What a check has not reached at its end is not known, whether it asks for a value or for what ran before.
#[test]
fn a_check_ends_at_its_bound() {
    let of_looks = Bound {
        looks: 1,
        ..Bound::default()
    };
    let of_time = Bound {
        time: Duration::ZERO,
        ..Bound::default()
    };
    let value = "find call of Store::write\nwhere in from_path\n\
                 must arg path from call of Home::path";
    let order = "find call of act\nwhere in behind\nmust after call of checked";
    for (lines, bound) in [(value, of_looks), (value, of_time), (order, of_time)] {
        let check = format!("check it\n{lines}");
        let held = run(&check).expect("an answer");
        assert_eq!(held.counted(), (1, 0, 0), "{held}");
        let ended = run_within(&check, bound).expect("an answer");
        assert_eq!(ended.counted(), (0, 0, 1), "{ended}");
        assert!(ended.to_string().contains("ended at its bound"), "{ended}");
    }
}
