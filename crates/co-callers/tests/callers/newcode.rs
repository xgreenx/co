//! Code that the index does not hold: what the change adds, and what others added since the index was made.

use std::collections::BTreeSet;

use co_callers::{
    Changed,
    Count,
    Place,
};
use co_core::System;

use crate::{
    Told as _,
    code::{
        LIB,
        Post,
    },
};

/// The trace of `size` in the program of [`Post`], from its caller on.
const UP: &str = "size < checked < deliver < SendArgs::run";

fn named<'c>(changed: &'c [Changed], name: &str) -> &'c Changed {
    changed
        .iter()
        .find(|changed| changed.name == name)
        .unwrap_or_else(|| panic!("{name} is not told"))
}

/// Its ways, the unsure steps marked.
fn ways(changed: &[Changed], name: &str) -> Vec<String> {
    named(changed, name)
        .ways
        .iter()
        .map(|way| way.told())
        .collect()
}

/// Two types with a method `late`, where `size` calls it on a value.
const LATE: &str = "\nstruct Reading {}\n\nimpl Reading {\n    fn late(&self) {\n        7;\n    }\n}\n\nstruct Verdict \
                    {}\n\nimpl Verdict {\n    fn late(&self) {\n        8;\n    }\n}\n";

/// Break: pass over a name that two bear.
#[test]
fn a_new_method_called_on_a_value_leads_up_though_another_has_its_name() {
    let changed = Post::new()
        .changed(&[("    1;\n}\n", &format!("    reading.late();\n}}\n{LATE}"))]);
    let up = UP.replace("size", "size?");
    for name in ["Reading::late", "Verdict::late"] {
        assert_eq!(
            ways(&changed, name)[0],
            format!("Command send: {up}"),
            "{name}"
        );
    }
}

/// Break: count a test of that name as another bearer of it.
#[test]
fn a_name_that_a_test_has_too_means_the_program_s() {
    let post = Post::new();
    post.write(
        "crates/post/src/config.rs",
        "pub fn a_size_is_told() {\n    2;\n}\n",
    );
    let changed = post.changed(&[("    1;", "    a_size_is_told();")]);
    let up = UP.replace("size", "size?");
    assert_eq!(
        ways(&changed, "config::a_size_is_told")[0],
        format!("Command send: {up}")
    );
}

/// A handler and the method that it calls have one name. Break: take the path before a word for no sign of its module.
#[test]
fn a_function_is_told_from_a_method_by_its_path() {
    let post = Post::new();
    post.write(
        "crates/post/src/routes/telegram.rs",
        "pub fn keys() {\n    state.telegram.keys();\n}\n",
    );
    post.write(
        "crates/post/src/telegram.rs",
        "struct Telegram {}\n\nimpl Telegram {\n    fn keys(&self) {\n        5;\n    }\n}\n",
    );
    let changed = post.changed(&[("    1;", "    routes::telegram::keys();")]);
    assert_eq!(
        ways(&changed, "routes::telegram::keys")[0],
        format!("Command send: {UP}")
    );
    assert_eq!(
        ways(&changed, "telegram::Telegram::keys")[0],
        format!("Command send: routes::telegram::keys? < {UP}")
    );
}

/// Breaks: let a chain end at the function that somebody else added; or tell that function's change as its neighbour's.
#[test]
fn a_trace_goes_through_what_others_added_since_the_index_was_made() {
    let post = Post::new();
    let between = "    between();\n}\n\nfn between() {\n    1;\n}\n";
    let base = post.change(&[("    1;\n}\n", between)]);
    let head = post.change(&[(
        "    1;\n}\n",
        "    fresh();\n}\n\nfn fresh() {\n    8;\n}\n",
    )]);
    let changed = post.reaches(&base, head).changed;
    let names: BTreeSet<&str> = changed
        .iter()
        .map(|changed| changed.name.as_str())
        .collect();
    assert_eq!(names, ["between", "fresh"].into());
    assert_eq!(
        ways(&changed, "fresh")[0],
        format!("Command send: between < {UP}")
    );
}

/// Break: read the change's own files alone.
#[test]
fn a_trace_goes_through_a_file_that_others_changed_since() {
    let post = Post::new();
    let other = "crates/post/src/other.rs";
    post.write(other, "pub fn middle() {\n    2;\n}\n");
    post.change(&[("    1;", "    other::middle();")]);
    post.write(other, "pub fn middle() {\n    deep::down();\n}\n");
    post.write("crates/post/src/deep.rs", "pub fn down() {\n    3;\n}\n");
    let base = post.commit();
    post.write("crates/post/src/deep.rs", "pub fn down() {\n    4;\n}\n");
    let changed = post.reaches(&base, post.commit()).changed;
    let names: Vec<&str> = changed
        .iter()
        .map(|changed| changed.name.as_str())
        .collect();
    assert_eq!(names, ["deep::down"]);
    assert_eq!(
        ways(&changed, "deep::down")[0],
        format!("Command send: other::middle < {UP}")
    );
}

/// Break: go on with the caller that the index knows.
#[test]
fn a_call_that_moved_to_another_function_is_that_one_s() {
    let split = "fn checked() {\n    apart();\n}\n\nfn apart() {\n    size();\n}";
    let changed = Post::new().changed(&[
        ("fn checked() {\n    size();\n}", split),
        ("    1;", "    4;"),
    ]);
    let up = UP.replace("size < ", "");
    assert_eq!(
        ways(&changed, "size")[0],
        format!("Command send: apart < {up}")
    );
}

/// Break: tell it by the name that it had.
#[test]
fn a_function_with_another_name_is_told_by_that_alone() {
    let changed = Post::new().changed(&[
        ("fn size() {", "fn length() {"),
        (
            "    size();\n}\n\nfn length",
            "    length();\n}\n\nfn length",
        ),
    ]);
    let names: Vec<&str> = changed
        .iter()
        .map(|changed| changed.name.as_str())
        .collect();
    assert_eq!(names, ["checked", "length"]);
    let up = UP.replace("size < ", "");
    assert_eq!(ways(&changed, "length")[0], format!("Command send: {up}"));
}

/// Break: join an implementation with its trait only where the index holds it.
#[test]
fn a_new_implementation_is_reached_by_its_trait() {
    let letter = "pub struct Letter {}\n\nimpl Carries for Letter {\n    fn carry() {\n        9;\n    }\n}\n\npub \
                  struct Post {}";
    let changed = Post::new().changed(&[("pub struct Post {}", letter)]);
    assert_eq!(
        ways(&changed, "Letter::carry"),
        [
            "Command look, untested: Carries::carry? < listed < WatchArgs::run",
            "Hook hook before-stop, untested: Carries::carry? < listed < StopArgs::run",
        ]
    );
}

/// Both functions have the name, and another change moved the trait's. Break: look for the trait's function by the line of
/// the call, and it is told as gone.
#[test]
fn an_implementation_keeps_its_trait_when_that_moves() {
    let post = Post::new();
    let base = post.change(&[
        ("pub trait Carries {\n    fn carry();\n}\n\n", ""),
        (
            "pub struct Settings {}",
            "pub trait Carries {\n    /// Carries it.\n    fn carry();\n}\n\npub struct Settings {}",
        ),
    ]);
    let head = post.change(&[("        2;", "        5;")]);
    let reaches = post.reaches(&base, head);
    assert_eq!(
        ways(&reaches.changed, "Post::carry")[0],
        "Command look, untested: Carries::carry? < listed < WatchArgs::run"
    );
    let gone = reaches.gaps.iter().find(|gap| gap.contains("gone"));
    assert_eq!(gone, None, "the trait's function is there");
}

/// Break: say of new code what is said of old code that nothing reaches.
#[test]
fn a_new_name_that_nothing_was_found_to_call_is_an_open_end() {
    let new = "    1;\n}\n\nfn lonely() {\n    below();\n}\n\nfn below() {\n    8;\n}\n";
    let changed = Post::new().changed(&[("    1;\n}\n", new)]);
    for name in ["lonely", "below"] {
        let one = named(&changed, name);
        assert_eq!(
            (one.ways.len(), one.open_end.as_deref()),
            (0, Some("lonely")),
            "{name}"
        );
    }
    let unread = Post::new().changed(&[("fn listed() {\n", "fn listed() {\n    0;\n")]);
    assert_eq!(named(&unread, "listed").open_end, None);
}

/// Break: give both the traces of either.
#[test]
fn of_two_with_one_name_each_has_its_own_traces() {
    let post = Post::new();
    let from = |of: &str| {
        format!(
            "impl From<{of}> for Reading {{\n    fn from() {{\n        6;\n    }}\n}}\n\n"
        )
    };
    let both = format!("{}{}fn size() {{", from("A"), from("B"));
    let head = post.change(&[("fn size() {", &both)]);
    let traces = post
        .index
        .traces(&post.asked(&post.base, &head), &System::default())
        .expect("git answers");
    let places: Vec<&Place> = traces.changed().map(|(_, at)| at).collect();
    assert_eq!(places.len(), 2);
    assert!(places.iter().all(|at| at.file == LIB) && places[0] != places[1]);
    assert_eq!(traces.count("Reading::from"), Count::All(0));
    for at in places {
        assert_eq!(traces.open_ends().get(at), Some(&"Reading::from"));
        assert_eq!(traces.count(("Reading::from", at)), Count::All(0));
    }
}

/// Break: walk the files that differ in the order of a hash.
#[test]
fn the_same_change_is_told_the_same_each_time() {
    let post = Post::new();
    let callers: Vec<String> = (0..6).map(|n| format!("by{n}")).collect();
    for by in &callers {
        post.write(
            &format!("crates/post/src/{by}.rs"),
            &format!("pub fn {by}() {{\n    deep::down();\n}}\n"),
        );
    }
    post.write("crates/post/src/deep.rs", "pub fn down() {\n    3;\n}\n");
    let calls: String = callers
        .iter()
        .map(|by| format!("    {by}::{by}();\n"))
        .collect();
    let head = post.change(&[("    1;\n", calls.as_str())]);
    let told = || {
        let traces = post
            .index
            .traces(&post.asked(&post.base, &head), &System::default())
            .expect("traces");
        let each: Vec<String> = traces.each("deep::down").map(|way| way.told()).collect();
        assert_eq!(each.len() % 6, 0);
        let first = traces.shortest("deep::down").first().map(|way| way.told());
        (each, first)
    };
    let all: Vec<_> = (0..20).map(|_| told()).collect();
    let orders: BTreeSet<_> = all.iter().map(|(each, _)| each.clone()).collect();
    let firsts: BTreeSet<_> = all.iter().map(|(_, first)| first.clone()).collect();
    assert_eq!((orders.len(), firsts.len()), (1, 1), "{firsts:?}");
}
