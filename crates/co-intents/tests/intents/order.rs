//! What ran before a place.

use super::{
    Says::{
        Holds,
        HoldsUnless,
        Not,
        NotUnless,
        Open,
    },
    says,
    told,
    why,
};

#[test]
fn one_call_stands_behind_another() {
    assert_eq!(
        says("find call of act\nmust after call of checked"),
        told([
            ("behind", Holds),
            ("behind_ignored", Holds),
            ("before", Not),
            ("behind_on_one_way", Not),
            ("behind_another", Holds),
            ("behind_some", Not),
            ("inner", Holds),
            ("behind_closure", Open),
            ("behind_handed", Open),
            ("behind_given", NotUnless),
            ("behind_a_made_closure", Not),
            ("behind_a_made_check", Open),
            ("behind_handed_on", NotUnless),
            ("behind_trait", Open),
            ("kept", Open),
            ("waited_for", Not),
            ("behind_kept", Open),
            ("behind_end", Open),
            ("behind_end_of_any", Open),
            ("behind_end_of_given", Open),
            ("behind_drop", Open),
            ("before_end", Not),
            ("handed", Open),
            ("behind_variable", Open),
            ("behind_borrowed", Open),
            ("behind_boxed", Open),
            ("behind_borrowed_function", Open),
            ("behind_a_trait_of_the_language", Open),
            ("behind_conversion", Open),
            ("behind_collect", Open),
            ("behind_other_variable", Not),
            ("from_str", Open),
        ])
    );
}

/// What a closure, a function that was handed on or a trait's function may run is no "never". A step that is done on some
/// ways alone stands before it all the same.
#[test]
fn one_call_never_stands_behind_another() {
    assert_eq!(
        says("find call of act\nmust not after call of checked"),
        told([
            ("behind", Not),
            ("behind_ignored", Not),
            ("before", Holds),
            ("behind_on_one_way", Not),
            ("behind_another", Not),
            ("behind_some", Not),
            ("inner", Not),
            ("behind_closure", Not),
            ("behind_handed", Open),
            ("behind_given", HoldsUnless),
            ("behind_a_made_closure", Holds),
            ("behind_a_made_check", Open),
            ("behind_handed_on", HoldsUnless),
            ("behind_trait", Open),
            ("kept", Open),
            ("waited_for", Holds),
            ("behind_kept", Open),
            ("behind_end", Open),
            ("behind_end_of_any", Open),
            ("behind_end_of_given", Open),
            ("behind_drop", Open),
            ("before_end", Holds),
            ("handed", Open),
            ("behind_variable", Not),
            ("behind_borrowed", Not),
            ("behind_boxed", Open),
            ("behind_borrowed_function", Open),
            ("behind_a_trait_of_the_language", Open),
            ("behind_conversion", Open),
            ("behind_collect", Open),
            ("behind_other_variable", Holds),
            ("from_str", Not),
        ])
    );
}

#[test]
fn one_call_stands_behind_another_on_some_way() {
    assert_eq!(
        says(
            "find call of act\nwhere in before or in behind_on_one_way or in inner\n\
              must maybe after call of checked"
        ),
        told([
            ("before", Not),
            ("behind_on_one_way", Holds),
            ("inner", Holds),
            ("from_str", Holds),
        ])
    );
}

#[test]
fn what_may_run_it_unseen_is_named() {
    let why = |function: &str| {
        why(&format!(
            "find call of act\nwhere in {function}\nmust after call of checked"
        ))
    };
    assert_eq!(
        [
            why("behind_closure"),
            why("behind_given"),
            why("behind_trait")
        ],
        [
            "Iter::for_each is handed a function that does it, cases.rs:242",
            "a function that was handed on runs there, cases.rs:254; a way from acts::behind_given comes without it",
            "Gate::pass is a trait's function, and one type's does it, cases.rs:298",
        ]
    );
}

/// Break: count the call of an async function as its run, where nobody waits for it or somebody does later.
#[test]
fn an_async_function_that_is_called_has_not_run_for_sure() {
    for (must, behind, before) in [("after", Not, Holds), ("not after", Holds, Not)] {
        let asked =
            format!("find call of futures::seen\nmust {must} call of futures::save");
        let expected = [
            ("never", Open),
            ("behind", behind),
            ("before", before),
            ("dropped", Open),
        ];
        assert_eq!(says(&asked), told(expected), "{must}");
    }
}
