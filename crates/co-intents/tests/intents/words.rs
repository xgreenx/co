//! The words of the language, over the facts of `small.rs`.

use super::{
    SMALL,
    Says::{
        Holds,
        HoldsUnless,
        Not,
        NotUnless,
        Open,
    },
    says_of,
    told,
    written_in,
};
use co_intents::{
    Answer,
    Bound,
    Check,
    CrateFacts,
    Outcome,
    Program,
};
use std::fs;
use tempfile::TempDir;

/// What the check of these lines finds in `small.rs`.
fn run(lines: &str) -> Answer {
    run_over(&SMALL, lines)
}

/// The same in the crate with these facts.
fn run_over(facts: &[u8], lines: &str) -> Answer {
    run_within(facts, lines, Bound::default())
}

/// The same within another bound.
fn run_within(facts: &[u8], lines: &str, bound: Bound) -> Answer {
    let folder = TempDir::new().expect("a folder");
    fs::write(folder.path().join("small.flow"), facts).expect("the facts");
    let facts = CrateFacts::read(folder.path()).expect("facts");
    let checks = Check::read(&format!("check it\n{lines}")).expect("a check");
    let program = Program::new(&facts);
    checks[0].run_within(&program, bound).expect("an answer")
}

/// The facts of a library with this code.
fn written_of(text: &str) -> Vec<u8> {
    let folder = TempDir::new().expect("a folder");
    fs::write(folder.path().join("many.rs"), text).expect("the code");
    written_in(folder.path(), "many", "lib", &[])
}

/// What it says of each place that is meant.
fn says(lines: &str) -> Vec<(String, super::Says)> {
    says_of(run(lines))
}

/// How many places are left aside since it is not known whether they are meant.
fn unclear(lines: &str) -> usize {
    run(lines).unclear.iter().map(|(_, of)| of.len()).sum()
}

/// One way to the second way out is behind the commit and the other is not: it fails on both.
#[test]
fn a_mixed_where_hides_no_failure() {
    assert_eq!(
        says(
            "find way out of landed\nwhere after call of Db::commit gave Ok\nmust not an error"
        ),
        told([("landed", Not), ("landed", Holds)])
    );
    assert_eq!(
        says(
            "find call of Store::write\nwhere in inner\nwhere after call of checked\n\
             must not arg path from a fixed value"
        ),
        told([("inner", Not)])
    );
}

#[test]
fn each_way_does_one_of_two() {
    let check = |function: &str| {
        says(&format!(
            "find call of Db::act\nwhere in {function}\n\
             must after call of asked or after call of owner"
        ))
    };
    assert_eq!(check("either"), told([("either", Holds)]));
    assert_eq!(check("same_way"), told([("same_way", Holds)]));
    assert_eq!(check("neither"), told([("neither", Not)]));
}

#[test]
fn a_case_is_followed_through_the_branches() {
    let gave = |function: &str, case: &str| {
        says(&format!(
            "find call of Db::act\nwhere in {function}\nmust after call of Db::commit gave {case}"
        ))
    };
    assert_eq!(gave("by_const", "Ok(true)"), told([("by_const", Holds)]));
    assert_eq!(gave("by_const", "Ok"), told([("by_const", Holds)]));
    assert_eq!(gave("by_const", "Ok(false)"), told([("by_const", Not)]));
    assert_eq!(gave("by_const", "Err"), told([("by_const", Not)]));
    // It is kept in a `bool`.
    assert_eq!(gave("by_bool", "Ok"), told([("by_bool", Open)]));
    // Something else may lie where the answer did, and on one way nobody asked for it.
    assert_eq!(gave("lent_answer", "Ok"), told([("lent_answer", Open)]));
    assert_eq!(
        gave("swapped_answer", "Ok"),
        told([("swapped_answer", Open)])
    );
    assert_eq!(gave("joined_answer", "Ok"), told([("joined_answer", Not)]));
}

#[test]
fn an_answer_is_asked_by_what_tells_its_cases_apart() {
    let check = "find way out of swallowed\nmust after call of checked";
    let answer = run(check);
    assert_eq!(answer.by_order, ["checked"]);
    assert_eq!(
        says(check),
        told([("swallowed", Holds), ("swallowed", Holds)])
    );
    assert_eq!(
        says(&format!("{check} gave Ok")),
        told([("swallowed", Holds), ("swallowed", Not)])
    );
}

#[test]
fn a_part_from_elsewhere_is_told() {
    let p = |function: &str, asks: &str| {
        says(&format!(
            "find call of Db::act\nwhere in {function}\nmust {asks}"
        ))
    };
    assert_eq!(
        p("mixed", "arg p from call of clean"),
        told([("mixed", Open)])
    );
    assert_eq!(
        p("mixed", "maybe arg p from call of clean"),
        told([("mixed", Open)])
    );
    assert_eq!(
        p("mixed", "not arg p from call of raw"),
        told([("mixed", Not)])
    );
    assert_eq!(
        p("whole", "arg p from call of clean"),
        told([("whole", Holds)])
    );
    // `taint` may write what it is lent.
    assert_eq!(
        p("lent_local", "not arg p from call of raw"),
        told([("lent_local", Open)])
    );
    assert_eq!(
        says(
            "find call of Store::write\nwhere in looped\nmust arg path from call of Home::path"
        ),
        told([("looped", Open)])
    );
}

#[test]
fn a_constant_counts_by_its_name_and_by_its_value() {
    let d = |asks: &str| {
        says(&format!(
            "find call of Db::wait\nwhere not in in_list\nmust {asks}"
        ))
    };
    assert_eq!(
        d("not arg d from const Duration::MAX"),
        told([("long", Not), ("max", Not), ("short", Holds)])
    );
    assert_eq!(
        d("arg d from const SHORT"),
        told([("long", Open), ("max", Open), ("short", Holds)])
    );
    assert_eq!(
        d("arg d from a fixed value"),
        told([("long", Holds), ("max", Holds), ("short", Holds)])
    );
}

/// A value's end may do a step, and is told as what may be.
#[test]
fn a_step_stands_behind_a_place() {
    let check = "find call of Db::act\nwhere in dropped or in scoped or in plain\n\
                 must then call of Db::save";
    assert_eq!(
        says(check),
        told([("dropped", Open), ("scoped", Open), ("plain", Holds)])
    );
    assert_eq!(
        says("find fn plain\nmust then call of Db::save"),
        told([("plain", Holds)])
    );
    assert_eq!(
        says("find fn by_const\nmust then call of Db::act here"),
        told([("by_const", Not)])
    );
}

#[test]
fn a_closure_runs_where_it_is_used_up() {
    let after = |function: &str, what: &str| {
        let check = format!("find call of Db::act\nwhere in {function}\nmust {what}");
        says(&check)
    };
    for (function, says) in [
        ("iterated", Holds),
        ("used_up", Holds),
        ("lately_plain", Holds),
        ("spawned", Open),
        ("boxed", Open),
        ("shared", Open),
        ("lazy", Open),
        ("perhaps", Open),
        ("lately_asked", Open),
    ] {
        assert_eq!(
            after(function, "after call of asked"),
            told([(function, says)])
        );
    }
    for (function, asks, says) in [
        ("lately", "then call of Db::save", Open),
        ("lately", "after call of Db::save", Open),
        ("lately_plain", "then call of Db::save", Holds),
    ] {
        assert_eq!(after(function, asks), told([(function, says)]));
    }
}

#[test]
fn an_async_function_runs_where_it_is_waited_for() {
    for (function, truth) in [("awaited", Holds), ("unpolled", Open)] {
        assert_eq!(
            says(&format!(
                "find call of Db::save\nwhere in {function}\nmust after call of Db::act"
            )),
            told([(function, truth)])
        );
    }
}

#[test]
fn a_field_is_set_and_read() {
    let check = "find set of Tip.at\nmust then call of Db::save";
    assert_eq!(says(check), told([("moved", Not), ("moved_first", Holds)]));
    assert_eq!(
        says("find set of Tip.at\nmust after call of Db::save"),
        told([("moved", Holds), ("moved_first", Not)])
    );
    assert_eq!(
        says(
            "find call of Db::save\nwhere in moved or in moved_first or in logged\n\
              must after set of Tip.at"
        ),
        told([("moved", Not), ("moved_first", Holds), ("logged", Not)])
    );
    // It is lent there, and what has it may change it.
    assert_eq!(
        says("find call of Db::save\nwhere in logged\nmust after set of Tip.log"),
        told([("logged", Open)])
    );
    assert_eq!(
        says("find set of Tip.at\nmust arg at from a fixed value"),
        told([("moved", Holds), ("moved_first", Holds)])
    );
}

#[test]
fn cases_and_fields_are_named() {
    assert_eq!(
        says("find fn lists\nmust names every case of Kind"),
        told([("lists", Holds)])
    );
    assert_eq!(
        says("find fn names\nmust names every case of Kind"),
        told([("names", Not)])
    );
    assert_eq!(
        says("find fn reads_all\nmust reads every field of Row"),
        told([("reads_all", Holds)])
    );
    assert_eq!(
        says("find fn checked\nmust reads every field of Row"),
        told([("checked", Not)])
    );
}

/// What is made in a constant that the compiler drew out of the function counts as made there.
#[test]
fn a_constant_of_a_function_is_made_in_it() {
    assert_eq!(
        says("find make of Kind::Two\nmust in named_kind"),
        told([("named_kind", Holds), ("lists", Not)])
    );
}

#[test]
fn a_failure_is_lost_or_handed_on() {
    let lost = says(
        "find call of Store::write\nwhere in swallowed or in hidden or in looked or in on \
         or in good or in handed\nmust not result lost",
    );
    assert_eq!(
        lost,
        told([
            ("good", Holds),
            ("swallowed", Not),
            ("handed", Not),
            ("hidden", Not),
            ("looked", Holds),
            ("on", Holds),
        ])
    );
    let on = "find call of Store::write\nwhere in on or in looked\nmust result handed on";
    assert_eq!(says(on), told([("looked", Not), ("on", Holds)]));
}

/// An answer is followed out of a function of ours again, and each way from where it is put is asked.
#[test]
fn a_failure_is_followed_on_each_way() {
    for (function, lost, on) in [
        ("lost_by_a_closure_perhaps", Open, Open),
        ("lost_elsewhere_perhaps", Open, Open),
        ("lost_in_a_closure_perhaps", Open, Open),
        ("lost_behind_ours", Not, Not),
        ("handed_on_behind_ours", Holds, Holds),
        ("lost_on_a_way", Not, Not),
        ("lost_on_no_way", Holds, Holds),
        ("stands_in", Open, Open),
    ] {
        for (must, truth) in [("not result lost", lost), ("result handed on", on)] {
            assert_eq!(
                says(&format!(
                    "find call of Db::commit\nwhere in {function}\nmust {must}"
                )),
                told([(function, truth)]),
                "{must}"
            );
        }
    }
    assert_eq!(
        says(
            "find call of Db::commit\nwhere in lost_by_the_next_one\nmust not result lost"
        ),
        told([("lost_by_the_next_one", Not), ("lost_by_the_next_one", Not)])
    );
}

/// Each line fits some ways, and no way fits both.
#[test]
fn two_lines_that_fit_other_ways_are_no_failure() {
    let apart = "find call of Db::act\nwhere in either\nwhere after call of asked\n";
    let must = "must after call of Db::save";
    assert_eq!(says(&format!("{apart}{must}")), told([("either", Not)]));
    assert_eq!(
        says(&format!("{apart}where after call of owner\n{must}")),
        told([("either", Open)])
    );
}

/// The facts hold the beginning of a long text alone.
#[test]
fn a_constant_that_was_cut_is_not_taken_for_another() {
    assert_eq!(
        says("find call of takes_a_text\nmust arg text from const WORDY"),
        told([("by_a_long_one", Open)])
    );
}

/// A closure that is run for each thing of a list repeats.
#[test]
fn a_place_repeats_in_a_loop() {
    assert_eq!(
        says(
            "find call of Store::write\nwhere in each or in on or in handed\nmust not in a loop"
        ),
        told([("handed", Not), ("each", Not), ("on", Holds)])
    );
    assert_eq!(
        says("find call of Db::wait\nwhere in in_list\nmust in a loop"),
        told([("in_list", Holds)])
    );
}

/// `inner` runs in each of its callers, and in `outer2` without the look.
#[test]
fn a_place_is_in_what_runs_its_function() {
    let check = |must: &str| {
        says(&format!(
            "find call of Store::write\nwhere in inner\nmust {must}"
        ))
    };
    assert_eq!(check("in outer"), told([("inner", Not)]));
    assert_eq!(check("maybe in outer"), told([("inner", Holds)]));
    assert_eq!(check("in outer or in outer2"), told([("inner", Holds)]));
    assert_eq!(check("after call of checked here"), told([("inner", Not)]));
}

#[test]
fn a_place_that_may_not_be_meant_is_counted_apart() {
    let check = "find call of Db::act\nwhere after call of Db::commit gave Ok(true)\n\
                 where not in by_bool\n\
                 where not in unwrapped_and_asked\nmust in by_const";
    let answer = run(check);
    assert_eq!(answer.outcome(), Outcome::Open, "{answer}");
    assert_eq!(answer.counted().1, 0, "{answer}");
    assert_ne!(unclear(check), 0, "{answer}");
    assert!(
        answer
            .to_string()
            .contains(" more: not known whether they are meant: "),
        "{answer}"
    );
}

/// The helper does it on one way and not on another, and the answer says where.
#[test]
fn a_helper_does_a_step_on_some_of_its_ways() {
    let check = |must: &str| {
        run(&format!(
            "find call of Db::act\nwhere in helped_by\nmust {must} call of asked"
        ))
    };
    assert_eq!(check("after").counted(), (0, 1, 0));
    assert_eq!(check("not after").counted(), (0, 1, 0));
    assert_eq!(check("maybe after").counted(), (1, 0, 0));
    assert_eq!(check("then").counted(), (0, 1, 0));
    assert!(
        check("after")
            .to_string()
            .contains("small::asks_some does it in some cases"),
        "{}",
        check("after")
    );
    // All ways of this one do it, though through others.
    assert_eq!(
        says("find call of Db::act\nwhere in helped_always\nmust after call of asked"),
        told([("helped_always", Holds)])
    );
}

/// A function that is handed on is that of its type: `String::clone` is no clone of ours.
#[test]
fn a_function_that_is_handed_on_is_of_its_type() {
    let check = |function: &str| {
        says(&format!(
            "find call of Db::act\nwhere in {function}\nmust not after call of Copied::clone"
        ))
    };
    assert_eq!(check("clones_texts"), told([("clones_texts", Holds)]));
    assert_eq!(check("clones_ours"), told([("clones_ours", Open)]));
}

/// A function of ours that gives `Ok` only where the step gave it stands for the step, by whichever case it says so.
#[test]
fn a_case_is_followed_into_helpers() {
    for (function, is) in [
        ("helped", Holds),
        ("helped_by_its_answer", Holds),
        ("helped_twice", Holds),
        ("helped_by_bool", Holds),
        ("helped_by_the_other", Not),
        ("helped_by_is_err", Holds),
        // It is not asked.
        ("helped_unasked", Open),
        ("helped_by_one_that_drops", Open),
        // It may be given without the step, or another step failed.
        ("helped_or_not", Open),
        ("helped_where_more_fails", Open),
        ("helped_by_one_that_runs_itself", Open),
        ("helped_by_a_changed_answer", Open),
        // What it knows already is `Some` too, behind an `ok()`.
        ("helped_by_a_known_one", Open),
    ] {
        let check = format!(
            "find call of Db::act\nwhere in {function}\nmust after call of Db::commit gave Ok"
        );
        assert_eq!(says(&check), told([(function, is)]));
    }
}

/// An answer's case is asked for through what hands it on, and by what tells one case from the other.
#[test]
fn a_case_is_followed_through_what_hands_it_on() {
    for (function, is) in [
        ("through_ours", Holds),
        ("through_some", Holds),
        ("through_one_of_two", Open),
        ("by_is_ok", Holds),
        ("by_is_err", Holds),
        ("by_the_other", Not),
        ("none_or_done", Holds),
        ("some_or_done", Not),
        ("asked_twice", Holds),
    ] {
        let check = format!(
            "find call of Db::act\nwhere in {function}\nmust after call of Db::commit gave Ok"
        );
        assert_eq!(says(&check), told([(function, is)]));
    }
}

/// Each no has a reason, also where nothing lies in the value, and where a step is done on another way alone.
#[test]
fn a_no_has_a_reason() {
    for (function, must, why) in [
        (
            "of_nothing",
            "arg p from call of clean",
            "nothing that is asked for lies in it",
        ),
        (
            "neither",
            "after call of asked here",
            "a way through small::neither goes without it",
        ),
    ] {
        let check = format!("find call of Db::act\nwhere in {function}\nmust {must}");
        let answer = run(&check);
        assert_eq!(answer.counted(), (0, 1, 0), "{answer}");
        assert!(answer.to_string().contains(why), "{answer}");
    }
}

/// A case belongs to its type: `Some` is no `Ok`, though a `?` calls both alike and `Result::ok` makes one of the other.
#[test]
fn a_case_is_that_of_its_own_type() {
    for (function, some, ok, both) in [
        ("some_by_a_question_mark", Open, Holds, Open),
        ("some_in_ok", Open, Holds, Holds),
        ("some_by_ok", Open, Holds, Open),
        ("some_by_a_helper", Open, Holds, Open),
    ] {
        for (case, is) in [("Some", some), ("Ok", ok), ("Ok(Some)", both)] {
            let check = format!(
                "find call of Db::act\nwhere in {function}\n\
                 must after call of Db::found gave {case}"
            );
            assert_eq!(says(&check), told([(function, is)]), "{case}");
        }
    }
}

#[test]
fn a_thread_of_a_scope_runs_at_any_time() {
    for must in ["after", "not after"] {
        assert_eq!(
            says(&format!(
                "find call of Db::act\nwhere in spawned_in_a_scope\nmust {must} call of asked"
            )),
            told([("spawned_in_a_scope", Open)])
        );
    }
}

#[test]
fn a_failure_is_lost_only_where_nobody_looks_at_it() {
    let lost = |function: &str| {
        says(&format!(
            "find call of Db::commit\nwhere in {function}\nmust not result lost"
        ))
    };
    assert_eq!(
        lost("dropped_in_a_closure"),
        told([("dropped_in_a_closure", Open)])
    );
    assert_eq!(lost("asked_by_a_bool"), told([("asked_by_a_bool", Holds)]));
    assert_eq!(
        lost("asked_for_nothing"),
        told([("asked_for_nothing", Not)])
    );
    // A future tells of a failure too, also where its code is not known: what an `.await` gives is followed.
    assert_eq!(
        says("find call of Later::sends\nmust not result lost"),
        told([("drops_a_later_one", Not), ("asks_a_later_one", Holds)])
    );
}

#[test]
fn an_answer_that_was_lent_may_be_a_failure() {
    assert_eq!(
        says("find way out of gives_a_lent_one_back\nmust not an error"),
        told([("gives_a_lent_one_back", Open)])
    );
}

#[test]
fn what_may_run_in_a_loop_without_an_end_is_not_known() {
    for must in ["then", "not then"] {
        assert_eq!(
            says(&format!(
                "find call of Db::act\nwhere in never_ends\nmust {must} call of Db::save"
            )),
            told([("never_ends", Open)])
        );
    }
}

#[test]
fn a_constant_counts_by_its_value_too() {
    assert_eq!(
        says("find call of takes_as_many\nmust arg n from const MOST"),
        told([
            ("by_its_name", Holds),
            ("by_its_value", Holds),
            ("by_another_name", Holds),
            ("by_another_value", Not),
        ])
    );
}

/// Each of them may have been asked for or not, which is more ways than anybody can count.
#[test]
fn many_answers_that_nobody_looks_at_end_soon() {
    assert_eq!(
        says(
            "find call of Db::act\nwhere in many_unasked\nmust after call of Db::commit gave Ok"
        ),
        told([("many_unasked", Open)])
    );
}

/// A field and a word in a macro's call are names in code that was not read.
#[test]
fn code_that_was_not_read_is_found_by_its_fields_and_macros() {
    for check in [
        "find read of Tip.log\nmust in F",
        "find read of Tip.*\nmust in F or in moved or in moved_first",
        "find call of hidden_word\nmust in F",
    ] {
        let check = check.replace("in F", "in logged");
        let answer = run(&check);
        assert_eq!(answer.outcome(), Outcome::Open, "{answer}");
    }
}

/// One run of a closure comes before the next one.
#[test]
fn a_closure_for_each_of_a_list_knows_of_its_other_runs() {
    for (function, must, truth) in [
        ("each_again", "not after", Open),
        ("each_again", "then", Holds),
        ("each_before", "not then", Open),
        ("each_before", "after", Holds),
        ("each_in_turn", "not after", Open),
        ("each_alone", "not after", Holds),
        ("each_alone", "not then", Holds),
    ] {
        assert_eq!(
            says(&format!(
                "find call of Db::act\nwhere in {function}\nmust {must} call of Db::save"
            )),
            told([(function, truth)]),
            "{must}"
        );
    }
}

/// A way that leaves a `bool` alone leaves in it what lay there before.
#[test]
fn a_case_kept_in_a_bool_from_before_the_call_is_not_known() {
    for (function, truth) in [
        ("by_bool_before", Open),
        ("by_bool_given", Open),
        ("by_bool_inside", Not),
        ("by_bool_of_a_call", Open),
        ("by_bool_worked_out", Open),
    ] {
        assert_eq!(
            says(&format!(
                "find call of Db::act\nwhere in {function}\nmust after call of Db::commit gave Ok"
            )),
            told([(function, truth)])
        );
    }
}

/// Both stand between the same two branches.
#[test]
fn a_step_finds_the_next_one_right_behind_it() {
    let then = |function: &str, must: &str| {
        says(&format!(
            "find set of Mark.at\nwhere in {function}\nmust {must} set of Mark.at"
        ))
    };
    assert_eq!(
        then("set_twice", "then"),
        told([("set_at", Not), ("set_twice", Holds)])
    );
    assert_eq!(
        then("set_perhaps_twice", "not then"),
        told([("set_perhaps", Holds), ("set_perhaps_twice", Not)])
    );
}

/// A call that names no function may do the step: both answers then hang on that call alone.
#[test]
fn an_answer_that_hangs_on_an_unnamed_call_says_so() {
    for (function, must, truth) in [
        ("hooked", "after", NotUnless),
        ("hooked", "not after", HoldsUnless),
        // It is done in any case, or not done on a way that has no such call.
        ("hooked_and_saved", "after", Holds),
        ("hooked_and_saved", "not after", Not),
        ("hooked_on_one_way", "after", Not),
        ("hooked_on_one_way", "not after", HoldsUnless),
        ("hooked_or_saved", "after", NotUnless),
        ("hooked_or_saved", "not after", Not),
        // The code names what runs there, so more than that call is not known.
        ("hooked_by_name", "after", Open),
        ("hooked_by_name", "not after", Open),
        // One way without it settles a no. A yes needs every way.
        ("hooked_or_by_name", "after", NotUnless),
        ("hooked_or_by_name", "not after", Open),
        ("hooked_behind", "then", NotUnless),
        ("hooked_behind", "not then", HoldsUnless),
        ("hooked_again", "after", NotUnless),
        ("hooked_again", "not after", HoldsUnless),
        ("below_a_hook", "after", Not),
        ("below_a_hook", "not after", HoldsUnless),
    ] {
        assert_eq!(
            says(&format!(
                "find call of Db::act\nwhere in {function}\nmust {must} call of Db::save"
            )),
            told([(function, truth)]),
            "{must}"
        );
    }
}

#[test]
fn a_case_hangs_on_an_unnamed_call_only_where_nobody_asks_for_it() {
    for (function, must, truth) in [
        ("hooked", "after call of Db::commit gave Ok", NotUnless),
        (
            "hooked_and_committed",
            "after call of Db::commit gave Ok",
            Holds,
        ),
        (
            "hooked",
            "after call of Db::save here or after call of Db::commit gave Ok",
            NotUnless,
        ),
    ] {
        assert_eq!(
            says(&format!(
                "find call of Db::act\nwhere in {function}\nmust {must}"
            )),
            told([(function, truth)]),
            "{must}"
        );
    }
}

/// Neither counts as a yes or a no, and the text shows each with its call.
#[test]
fn what_hangs_on_an_unnamed_call_is_told_apart() {
    for (must, unless, shown) in [
        ("after", (0, 1), "  no unless   small.rs:"),
        ("not after", (1, 0), "  yes unless  small.rs:"),
    ] {
        let answer = run(&format!(
            "find call of Db::act\nwhere in hooked\nmust {must} call of Db::save"
        ));
        assert_eq!(answer.counted(), (0, 0, 0), "{answer}");
        assert_eq!(answer.unless(), unless, "{answer}");
        assert_eq!(answer.outcome(), Outcome::Open, "{answer}");
        let text = answer.to_string();
        let line = text.lines().find(|line| line.starts_with(shown));
        let line = line.unwrap_or_else(|| panic!("{text}"));
        assert!(
            line.contains(": a function that was handed on runs there, small.rs:"),
            "{line}"
        );
    }
}

/// Whoever has the borrow changes the field, and not the place that lends it.
#[test]
fn a_lent_field_is_changed_where_the_borrow_is_used() {
    for (function, must, truth) in [
        ("lent_at_once", "then", Holds),
        ("lent_before", "then", Open),
        ("lent_before", "after", Holds),
        ("lent_before", "not after", Open),
        ("lent_and_done", "then", Holds),
        ("lent_and_done", "not after", Holds),
        ("lent_by_parts", "then", Open),
        ("lent_by_parts", "not after", Open),
        ("lent_to_one_that_saves", "not after", Open),
        ("lent_to_one_that_saves", "not then", Open),
        ("lent_to_the_caller", "not after", Open),
    ] {
        assert_eq!(
            says(&format!(
                "find set of Book.log\nwhere in {function}\nmust {must} call of Db::save"
            )),
            told([(function, truth)]),
            "{must}"
        );
    }
    assert_eq!(
        says(
            "find set of Book.log\nwhere in lent_before\nmust then call of Db::save here"
        ),
        told([("lent_before", Open)])
    );
    assert_eq!(
        says("find set of Book.log\nwhere in lent_in_a_loop\nmust in a loop"),
        told([("lent_in_a_loop", Holds)])
    );
    // As a step it is done there too.
    for must in ["then", "not then"] {
        assert_eq!(
            says(&format!(
                "find call of Db::act\nwhere in lent_around_an_act\nmust {must} set of Book.log"
            )),
            told([("lent_around_an_act", Open)])
        );
    }
    assert_eq!(
        says(
            "find call of Db::act\nwhere in lent_around_an_act\nmust not after set of Book.log"
        ),
        told([("lent_around_an_act", Holds)])
    );
}

/// What one of them comes to is known only once the other is.
#[test]
fn functions_that_run_one_another_are_settled_together() {
    for (function, truth) in [("by_a_round", Not), ("by_a_round_that_runs", Open)] {
        assert_eq!(
            says(&format!(
                "find call of Db::save\nwhere in {function}\nmust after call of Db::act"
            )),
            told([(function, truth)])
        );
    }
    assert_eq!(
        says("find fn by_a_round\nmust then call of Db::act"),
        told([("by_a_round", Not)])
    );
}

/// What no rule names is not known, and a function that answers with the failure is followed by its answer.
#[test]
fn a_function_of_the_language_looks_at_a_failure_only_by_a_rule() {
    for (function, truth) in [
        ("lost_by_err", Not),
        ("looked_at_by_err", Holds),
        ("lost_by_and", Not),
        ("lost_by_a_loop", Not),
        ("looked_at_by_unwrap", Holds),
        ("kept_in_a_list", Holds),
        ("given_to_no_rule", Open),
    ] {
        assert_eq!(
            says(&format!(
                "find call of Db::commit\nwhere in {function}\nmust not result lost"
            )),
            told([(function, truth)])
        );
    }
}

/// What is done with a borrow decides only where the answer itself goes nowhere behind it.
#[test]
fn what_is_done_with_a_borrow_leaves_the_answer_where_it_is() {
    for (function, lost, on) in [
        ("lent_to_nobody", Holds, Holds),
        ("lent_to_nobody_and_lost", Not, Not),
        ("lent_and_dropped", Holds, Holds),
        ("lent_and_looked_at", Holds, Holds),
        ("looked_at_on_a_way", Holds, Not),
        ("seen_again_and_again", Holds, Not),
    ] {
        for (must, truth) in [("not result lost", lost), ("result handed on", on)] {
            assert_eq!(
                says(&format!(
                    "find call of Db::commit\nwhere in {function}\nmust {must}"
                )),
                told([(function, truth)]),
                "{must}"
            );
        }
    }
}

/// Each kind of use of an answer, of a borrow of it and of what is said of it is asked on each way.
#[test]
fn an_answer_is_looked_at_on_each_way() {
    for (function, lost, on) in [
        ("way_by_itself", Not, Not),
        ("way_by_a_borrow", Not, Not),
        ("way_by_its_failure", Not, Not),
        ("way_by_ours", Not, Not),
        ("way_by_ours_and_then_all", Holds, Not),
        ("way_by_what_ours_says", Not, Not),
        ("way_by_what_ours_gives", Not, Not),
        ("all_by_what_ours_gives", Holds, Not),
        ("way_by_a_part", Not, Not),
        ("way_by_a_match", Not, Not),
        ("all_by_a_match", Holds, Not),
        ("way_by_a_bool", Not, Not),
        ("way_by_a_turned_bool", Not, Not),
        ("all_by_a_turned_bool", Holds, Not),
        ("way_by_equal", Not, Not),
        ("all_by_equal", Holds, Not),
        ("all_by_print", Holds, Not),
        ("by_a_copy", Holds, Holds),
        ("all_by_one_that_warns", Holds, Not),
        ("all_by_one_that_takes_it", Holds, Not),
        ("lost_by_one_that_says", Not, Not),
    ] {
        answer_of_commit(function, lost, on);
    }
    assert_eq!(
        says("find call of asked_of\nmust not result lost"),
        told([
            ("asked_last", Holds),
            ("copied_and_asked", Holds),
            ("copied_and_left", Not),
        ])
    );
}

/// An answer that is put into something is followed there; what is not followed is not known.
#[test]
fn an_answer_that_lies_in_something_is_followed() {
    for (function, lost, on) in [
        ("in_a_pair", Not, Not),
        ("in_a_pair_beside", Not, Not),
        ("in_a_pair_looked_at", Holds, Not),
        ("in_a_struct", Not, Not),
        ("in_a_struct_beside", Not, Not),
        ("in_a_struct_looked_at", Holds, Not),
        ("in_a_struct_handed_on", Holds, Holds),
        ("in_a_struct_of_ours", Not, Not),
        ("in_a_struct_that_looks", Open, Open),
        ("in_a_some", Not, Not),
        ("in_a_some_asked_for", Not, Not),
        ("in_a_field_of_its_own", Not, Not),
        ("in_a_field_that_stays", Holds, Not),
        ("in_a_list_of_its_own", Open, Open),
        ("in_a_list_it_owns", Open, Open),
        ("in_a_cell_that_stays", Holds, Not),
        ("in_a_closure", Open, Open),
        ("by_a_conversion", Not, Not),
        ("by_an_into", Open, Open),
        ("stands_in_for_another", Open, Open),
        ("behind_another", Open, Open),
        ("kept_by_then", Open, Open),
        ("by_a_drop", Not, Not),
        ("by_a_drop_that_looks", Open, Open),
    ] {
        answer_of_commit(function, lost, on);
    }
}

/// Behind another value in its place nothing is told of the answer, and behind a borrow that may change it that is not known.
#[test]
fn an_answer_may_give_way_to_another() {
    for (function, lost, on) in [
        ("replaced_and_looked_at", Not, Not),
        ("replaced_and_handed_on", Not, Not),
        ("replaced_and_told", Open, Open),
        ("changed_by_ours", Open, Open),
        ("changed_here", Open, Open),
        ("changed_by_a_swap", Open, Open),
        ("changed_by_ours_and_asked", Open, Open),
        ("changed_here_and_asked", Not, Not),
        ("looked_at_and_changed", Holds, Not),
        ("lent_to_be_changed", Holds, Holds),
    ] {
        answer_of_commit(function, lost, on);
    }
    assert_eq!(
        says("find call of Db::found_one\nmust result handed on"),
        told([("found_and_taken", Open)])
    );
}

/// What becomes of the answer of `Db::commit` in this function.
fn answer_of_commit(function: &str, lost: super::Says, on: super::Says) {
    for (must, truth) in [("not result lost", lost), ("result handed on", on)] {
        assert_eq!(
            says(&format!(
                "find call of Db::commit\nwhere in {function}\nmust {must}"
            )),
            told([(function, truth)]),
            "{must}"
        );
    }
}

/// Behind an `unwrap` only the good case comes back.
#[test]
fn an_unwrap_asks_for_the_case() {
    for (function, case, truth) in [
        ("unwrapped", "Ok", Holds),
        ("unwrapped", "Err", Not),
        ("unwrapped_as_a_failure", "Ok", Not),
        ("unwrapped_as_a_failure", "Err", Holds),
        ("unwrapped_and_asked", "Ok(true)", Holds),
        ("unwrapped_and_asked", "Ok(false)", Not),
    ] {
        assert_eq!(
            says(&format!(
                "find call of Db::act\nwhere in {function}\nmust after call of Db::commit gave {case}"
            )),
            told([(function, truth)]),
            "{case}"
        );
    }
}

/// An `.await` asks again until the answer is there, which is no loop of the code.
#[test]
fn a_loop_that_waits_is_a_loop() {
    for (function, truth) in [("waits_in_a_loop", Holds), ("waits_once", Not)] {
        assert_eq!(
            says(&format!(
                "find call of Db::act\nwhere in {function}\nmust in a loop"
            )),
            told([(function, truth)])
        );
    }
}

#[test]
fn a_closure_that_is_called_by_its_name_runs_there() {
    for (function, truth) in [("named_closure", Holds), ("named_closure_before", Not)] {
        assert_eq!(
            says(&format!(
                "find call of Db::act\nwhere in {function}\nmust after call of asked"
            )),
            told([(function, truth)])
        );
    }
}

#[test]
fn places_that_a_derive_wrote_are_told() {
    let answer = run("find call of Inside::clone\nmust in asked");
    assert!(
        answer
            .to_string()
            .contains("only code that a `derive` wrote"),
        "{answer}"
    );
}

/// Far more functions than may wait inside of one another: none runs what it is handed.
#[test]
fn a_long_chain_of_functions_is_followed_to_its_end() {
    let mut text =
        "pub struct Db;\nimpl Db { pub fn act(&self) {} pub fn save(&self) {} }\n\
                    fn f0(_: &dyn Fn()) {}\n"
            .to_owned();
    for n in 1..=230 {
        text += &format!("fn f{n}(run: &dyn Fn()) {{ f{}(run) }}\n", n - 1);
    }
    text += "pub fn first(s: &Db) { f230(&|| s.act()); s.save(); }\n";
    assert_eq!(
        says_of(run_over(
            &written_of(&text),
            "find call of Db::save\nmust after call of Db::act"
        )),
        told([("first", Not)])
    );
}

/// Each of them hands the borrow on three times, and one that runs itself does at ten places: each is looked at once.
#[test]
fn an_answer_that_is_lent_on_many_ways_ends_soon() {
    let mut text = "pub fn act() -> Result<u32, String> { Ok(1) }\n\
                    fn f0(r: &Result<u32, String>) -> bool { r.is_ok() }\n"
        .to_owned();
    for n in 1..=40 {
        let call = format!("f{}(r)", n - 1);
        text += &format!(
            "fn f{n}(r: &Result<u32, String>) -> bool {{ {call} && {call} && {call} }}\n"
        );
    }
    text += "pub fn first() -> bool { let done = act(); f40(&done) }\n";
    let bound = Bound {
        steps: 2_000,
        ..Bound::default()
    };
    let facts = written_of(&text);
    let check = "find call of act\nmust not result lost";
    assert_eq!(
        says_of(run_within(&facts, check, bound)),
        told([("first", Holds)])
    );
    // The walk takes its steps from the bound of the check.
    let bound = Bound { steps: 5, ..bound };
    assert_eq!(
        says_of(run_within(&facts, check, bound)),
        told([("first", Open)])
    );
}

/// Each run of `walk` wraps what it is lent once more.
#[test]
fn an_answer_that_is_wrapped_again_and_again_ends_soon() {
    let text = "pub struct Scope<'a> { above: Option<&'a Scope<'a>>, deep: bool }\n\
                fn is_deep() -> bool { true }\n\
                fn walk(at: &Scope, n: u32) {\n\
                    if n > 0 { walk(&Scope { above: Some(at), deep: false }, n - 1) }\n\
                }\n\
                pub fn first() { let deep = is_deep(); walk(&Scope { above: None, deep }, 3); }\n\
                pub fn below(at: &Scope) -> bool { at.above.is_some() && at.deep }\n";
    let bound = Bound {
        steps: 2_000,
        ..Bound::default()
    };
    let check = "find call of is_deep\nmust not result lost";
    assert_eq!(
        says_of(run_within(&written_of(text), check, bound)),
        told([("first", Not)])
    );
}

/// The type of a failure may have code of its own, which a `?` does not run where the answer is good.
#[test]
fn a_question_mark_takes_out_what_the_good_case_holds() {
    assert_eq!(
        says(
            "find call of Db::act\nwhere in behind_an_own_failure\nmust arg p from call of sized"
        ),
        told([("behind_an_own_failure", Holds)])
    );
}
