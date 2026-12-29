//! The large functions that a change makes larger.

use co_lints::{
    Bounds,
    Edited,
    Lint,
};

/// The lint's name.
const GROWING: &str = "growing-function";

/// `lines` lines of code.
fn body(lines: usize) -> String {
    (0..lines).map(|line| format!("  step({line})\n")).collect()
}

/// What is asked of a change of `path` from `before` to `after`, `line: what` of each.
fn asked(path: &str, before: Option<&str>, after: &str) -> Vec<String> {
    asked_over(&[], path, before, after)
}

/// The same where a function is large that has more than so many `lines`.
fn asked_from(lines: usize, path: &str, before: &str, after: &str) -> Vec<String> {
    let bounds = Bounds {
        lines,
        ..Bounds::default()
    };
    let edited = Edited {
        path,
        before: Some(before),
        after: Some(after),
        below: &[],
    };
    edited.asked(bounds)
}

/// The same of a change that stands on others, at whose heads the file has the texts `below`.
fn asked_over(
    below: &[String],
    path: &str,
    before: Option<&str>,
    after: &str,
) -> Vec<String> {
    let edited = Edited {
        path,
        before,
        after: Some(after),
        below,
    };
    edited.asked(Bounds::default())
}

/// What is asked of one change, `line: what` of each.
trait Asked {
    fn asked(&self, bounds: Bounds) -> Vec<String>;
}

impl Asked for Edited<'_> {
    fn asked(&self, bounds: Bounds) -> Vec<String> {
        let (found, unread) = Lint::in_file(Lint::ALL.iter(), bounds, self);
        assert_eq!(unread, None);
        let found = found.iter().filter(|found| found.lint.as_str() == GROWING);
        found
            .map(|found| format!("{}: {}", found.find.line, found.find.says))
            .collect()
    }
}

/// Breaks: ask of a small function, of a few lines more, of one that is new, or of one that got shorter.
#[test]
fn a_function_over_two_hundred_lines_that_grows_by_ten_is_asked_about() {
    let draw = |lines| {
        let body = body(lines);
        format!("import a from 'a'\nfunction draw() {{\n{body}}}\n")
    };
    let says = |has, more| {
        vec![format!(
            "2: `draw` has {has} lines, {more} more than before"
        )]
    };
    for (before, after, asks) in [
        (Some(250), 260, says(262, 10)),
        (Some(150), 199, says(201, 49)),
        (Some(250), 259, vec![]),
        (Some(150), 198, vec![]),
        (Some(300), 250, vec![]),
        (None, 300, vec![]),
    ] {
        let was = before.map(draw);
        let found = asked("page.ts", was.as_deref(), &draw(after));
        assert_eq!(found, asks, "from {before:?} to {after}");
    }
}

/// Breaks: know functions by the word `function` alone, or a method without its class.
#[test]
fn each_way_to_name_a_function_is_known() {
    for (open, close, name) in [
        ("export const draw = async () => {", "}", "draw"),
        ("const draw = function () {", "}", "draw"),
        ("function* draw() {", "}", "draw"),
        ("page.draw = () => {", "}", "page.draw"),
        ("const page = { draw: () => {", "} }", "draw"),
        ("const page = { draw() {", "} }", "draw"),
        ("class Page { draw() {", "} }", "Page.draw"),
        ("class Page { draw = () => {", "} }", "Page.draw"),
    ] {
        for path in ["page.ts", "page.tsx", "page.mjs"] {
            let draw = |lines| format!("{open}\n{}{close}\n", body(lines));
            let found = asked(path, Some(&draw(210)), &draw(230));
            let asks = format!("1: `{name}` has 232 lines, 20 more than before");
            assert_eq!(found, [asks], "{open} in {path}");
        }
    }
}

/// Breaks: ask of the outer function for what its inner one grew by; or hold back an outer one that grew itself.
#[test]
fn of_two_functions_the_one_that_grew_is_asked_about() {
    let text = |outer, inner| {
        let (outer, inner) = (body(outer), body(inner));
        format!("function page() {{\n{outer}function row() {{\n{inner}}}\n}}\n")
    };
    let before = text(20, 250);
    let inner = asked("page.ts", Some(&before), &text(20, 270));
    assert_eq!(inner, ["22: `page.row` has 272 lines, 20 more than before"]);
    let both = asked("page.ts", Some(&before), &text(40, 270));
    assert_eq!(
        both,
        [
            "1: `page` has 314 lines, 40 more than before",
            "42: `page.row` has 272 lines, 20 more than before"
        ]
    );
}

/// Breaks: count by the usual bound where another one is set, in the function or in its whole file.
#[test]
fn a_function_is_large_from_the_set_number_of_lines_on() {
    let of = |lines: usize| format!("function f() {{\n{}}}\n", body(lines));
    let asks = |lines| asked_from(lines, "a.ts", &of(60), &of(80));
    assert_eq!(asks(81), ["1: `f` has 82 lines, 20 more than before"]);
    assert_eq!(asks(82), [""; 0]);
}

/// Break: compare a function with another one of its name.
#[test]
fn two_functions_of_one_name_are_told_apart_by_their_order() {
    let one = |lines| format!("{{\n  const load = () => {{\n{}  }}\n}}\n", body(lines));
    let text = |second| format!("{}{}", one(5), one(second));
    let found = asked("page.ts", Some(&text(250)), &text(265));
    assert_eq!(found, ["11: `load` has 267 lines, 15 more than before"]);
}

/// Breaks: count what a change below adds; compare with the shortest of several, or with one of them alone; or ask about
/// nothing more where the one below lacks the function or does not read.
#[test]
fn a_function_that_grew_in_a_change_below_is_asked_about_there() {
    let of = |lines: usize| format!("function f() {{\n{}}}\n", body(lines));
    let (before, after) = (of(195), of(220));
    let over = |below: &[String]| asked_over(below, "a.ts", Some(&before), &after);
    assert_eq!(over(&[of(215)]), [""; 0]);
    assert_eq!(over(&[of(195), of(215)]), [""; 0]);
    assert_eq!(over(&[of(215), of(195)]), [""; 0]);
    assert_eq!(
        over(&[of(205)]),
        ["1: `f` has 222 lines, 15 more than before"]
    );
    for other in ["function g() {}\n", "const = ;"] {
        let all = ["1: `f` has 222 lines, 25 more than before"];
        assert_eq!(over(&[other.to_owned()]), all, "{other}");
    }
}
