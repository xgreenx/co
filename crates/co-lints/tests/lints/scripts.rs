//! What the checks of TypeScript and JavaScript find, and what they leave alone.

use std::collections::BTreeSet;

use co_lints::{
    Edited,
    Find,
    Project,
    Script,
};

/// Each find as `path:line says`.
trait Told {
    /// The lines.
    fn told(&self) -> Vec<String>;
}

impl Told for Vec<(String, Find)> {
    fn told(&self) -> Vec<String> {
        let told = |(path, Find { line, says, .. }): &(String, Find)| {
            format!("{path}:{line} {says}")
        };
        self.iter().map(told).collect()
    }
}

/// The project of the files `after`, and as it was when it held `before`.
fn sides(before: &[(&str, &str)], after: &[(&str, &str)]) -> (Project, Project) {
    let text = |files: &[(&str, &str)], path: &str| -> Option<String> {
        let held = files.iter().find(|(place, _)| *place == path);
        held.map(|(_, text)| (*text).to_owned())
    };
    let paths: BTreeSet<&str> =
        before.iter().chain(after).map(|(path, _)| *path).collect();
    let texts: Vec<_> = paths
        .into_iter()
        .map(|path| (path, text(before, path), text(after, path)))
        .filter(|(_, before, after)| before != after)
        .collect();
    let changed: Vec<Edited<'_>> = texts
        .iter()
        .map(|(path, before, after)| Edited {
            path,
            before: before.as_deref(),
            after: after.as_deref(),
            below: &[],
        })
        .collect();
    let project = Project::of(after.iter().copied());
    let before = project.before(&changed);
    (project, before)
}

/// The values that stand twice since `before` became `after`.
fn doubles(before: &[(&str, &str)], after: &[(&str, &str)]) -> Vec<String> {
    let (after, before) = sides(before, after);
    after.new_doubles(&before).told()
}

/// Break: leave the parser's own stack to the text, or drop the whole file for one mistake in it.
#[test]
fn a_text_that_nests_deep_ends_nothing_and_a_broken_one_gives_the_rest() {
    let deep = format!("{}1{}", "(".repeat(100_000), ")".repeat(100_000));
    let deep = Script::of("a.ts", &deep).expect("it is read");
    assert!(deep.nodes().count() > 100_000);
    let broken = "const = ;\nconst ink = '#123ABC';";
    let again = "const lamp = '#123ABC';";
    assert_eq!(
        doubles(&[("b.ts", again)], &[("a.ts", broken), ("b.ts", again)]),
        ["a.ts:2 `ink` is '#123ABC', and so is `lamp` at b.ts:1"]
    );
}

/// Breaks: miss a text that stands under another name, or a number of the same name in another file; or ask at both places.
#[test]
fn a_value_written_down_again_is_asked_about_at_the_new_place() {
    let old = (
        "a.ts",
        "export const deadline = 3_000;\nconst ink = '#123ABC';",
    );
    let new = (
        "b.ts",
        "const DEAD_LINE = 3000 as const;\nconst line = '#123ABC';",
    );
    assert_eq!(
        doubles(&[old], &[old, new]),
        [
            "b.ts:1 `DEAD_LINE` is 3000, and so is `deadline` at a.ts:1",
            "b.ts:2 `line` is '#123ABC', and so is `ink` at a.ts:2",
        ]
    );
    assert_eq!(doubles(&[], &[old, new]).len(), 2, "one of the two asks");
    assert_eq!(doubles(&[old, new], &[old, new]), Vec::<String>::new());
}

/// Breaks: ask about a number whose name each file exports as its own; or let another file's text, or a name that a file keeps
/// to itself, excuse one that is equal.
#[test]
fn a_number_that_differs_by_its_file_is_left_alone() {
    let points = |power: u8| format!("export const POINTS = 2 ** {power};");
    let (same, other) = (points(18), points(17));
    let two = [("a.ts", &*same), ("b.ts", &*same)];
    assert_eq!(
        doubles(&[], &two),
        ["b.ts:1 `POINTS` is 2**18, and so is `POINTS` at a.ts:1"]
    );
    let three = [two[0], two[1], ("c.ts", &*other)];
    assert_eq!(doubles(&[], &three), Vec::<String>::new());
    let own = [
        "const MOST = 1024;",
        "const MOST = 1024;",
        "const MOST = 8000;",
    ];
    let own = [("a.ts", own[0]), ("b.ts", own[1]), ("c.ts", own[2])];
    assert_eq!(doubles(&[], &own).len(), 1);
    let texts = [
        ("a.ts", "const ink = '#123ABC';"),
        ("b.ts", "const ink = '#123ABC';"),
        ("c.ts", "const ink = '#456DEF';"),
    ];
    assert_eq!(doubles(&[], &texts).len(), 1);
}

/// Breaks: ask about two numbers of different names, about `false` and other words of the language, a name of something else,
/// a short value, or a variable that changes.
#[test]
fn values_that_are_alike_by_chance_are_left_alone() {
    let one = "const most = 1024;\nconst off = false;\nconst list = names;\nconst all = [...names];\nconst n = 100;\nlet word = 'pressed';\nconst call = make('pressed');";
    let other = "const clouds = 1024;\nconst shown = false;\nconst order = names;\nconst every = [...names];\nconst n = 100;\nlet said = 'pressed';\nconst done = make('pressed');";
    assert_eq!(
        doubles(&[], &[("a.ts", one), ("b.ts", other)]),
        Vec::<String>::new()
    );
}

/// Breaks: ask about a sample of a test, or name one as the value that stands already; or take a file for a test whose name
/// only begins like one.
#[test]
fn the_values_of_tests_are_their_own() {
    let text = "const began = '2026-01-01T10:00:00Z';";
    for test in ["src/a.test.ts", "tests/a.ts", "e2e/a.mjs", "src/a.spec.tsx"] {
        for (path, other) in
            [(test, "tests/b.ts"), (test, "src/b.ts"), ("src/b.ts", test)]
        {
            assert_eq!(
                doubles(&[(other, text)], &[(other, text), (path, text)]),
                [""; 0],
                "{path}, {other}"
            );
        }
    }
    let (old, new) = (("src/a.ts", text), ("src/testing.ts", text));
    assert_eq!(doubles(&[old], &[old, new]).len(), 1);
}

/// Break: read a file that holds declarations alone, or none of those with an ending of their own.
#[test]
fn a_script_is_known_by_its_name() {
    for path in ["a.ts", "a/b.tsx", "x.test.mjs", "x.js", "x.cts"] {
        assert!(Script::is_at(path), "{path}");
    }
    for path in ["a.d.ts", "a.json", "a.rs", "ts"] {
        assert!(!Script::is_at(path), "{path}");
    }
}

/// Breaks: give the whole file for a line outside of its functions; leave a comment without its statement, or give a statement that of
/// the one before it; go into the name before a long argument on one line; or call a function one of its own that only
/// hands others on.
#[test]
fn a_line_is_held_by_its_statement_and_by_each_node_in_it() {
    let text = "// The fares.
import fs from 'fs'; // read

/* Each week. */
// In coins.
export const FARES = [
  { week: 1 },
  { week: 2 },
];

describe('a train', () => {
  it('departs', async () => {
    ring();
    await leaves();
  });
});
// The end.
";
    let script = Script::of("a.mjs", text).expect("it is read");
    let held = |line| {
        let holders = script.around(&[line]).into_iter().flatten();
        let lines = holders.map(|one| (one.lines, one.is_function));
        lines.collect::<Vec<_>>()
    };
    let outer = |line| held(line).first().map(|(lines, _)| lines.clone());
    for (line, lines) in [
        (1, Some(1..3)),
        (2, Some(2..3)),
        (3, None),
        (4, Some(4..10)),
        (8, Some(6..10)),
        (11, Some(11..17)),
        (13, Some(11..17)),
        (17, Some(17..18)),
        (18, None),
    ] {
        assert_eq!(outer(line), lines, "{line}");
    }
    assert!(held(8).contains(&(8..9, false)), "{:?}", held(8));
    assert!(held(6).contains(&(6..10, false)), "{:?}", held(6));
    let functions = |line| {
        let held = held(line).into_iter();
        let functions = held.filter(|(_, is_function)| *is_function);
        functions.map(|(lines, _)| lines).collect::<Vec<_>>()
    };
    assert_eq!(functions(13).first(), Some(&(12..16)));
    assert!(functions(11).is_empty(), "{:?}", functions(11));
}
