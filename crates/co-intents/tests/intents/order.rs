//! What ran before a place.

use super::{
    Says::{
        Holds,
        Not,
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
            ("behind_some", Open),
            ("inner", Holds),
            ("behind_closure", Open),
            ("behind_handed", Open),
            ("behind_given", Open),
            ("behind_a_made_closure", Not),
            ("behind_a_made_check", Open),
            ("behind_handed_on", Open),
            ("behind_trait", Open),
            ("kept", Open),
            ("waited_for", Open),
            ("behind_kept", Holds),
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

/// What a closure, a function that was handed on or a trait's function may run is no "never".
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
            ("behind_some", Open),
            ("inner", Not),
            ("behind_closure", Open),
            ("behind_handed", Open),
            ("behind_given", Open),
            ("behind_a_made_closure", Holds),
            ("behind_a_made_check", Open),
            ("behind_handed_on", Open),
            ("behind_trait", Open),
            ("kept", Open),
            ("waited_for", Open),
            ("behind_kept", Not),
            ("behind_end", Open),
            ("behind_end_of_any", Open),
            ("behind_end_of_given", Open),
            ("behind_drop", Open),
            ("before_end", Holds),
            ("handed", Open),
            ("behind_variable", Open),
            ("behind_borrowed", Open),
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
            ("inner", Holds)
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
            "Iter::for_each is handed a function that runs it, line 242",
            "a function that was handed on runs there, line 254",
            "Gate::pass is a trait's function, and one type's runs it, line 298",
        ]
    );
}

/// Break: count the call of an async function as its run, where nobody waits for it or somebody does later.
#[test]
fn an_async_function_that_is_called_has_not_run_for_sure() {
    let open = told(["never", "behind", "before", "dropped"].map(|name| (name, Open)));
    for must in ["after", "not after"] {
        let asked =
            format!("find call of futures::seen\nmust {must} call of futures::save");
        assert_eq!(says(&asked), open, "{must}");
    }
}
