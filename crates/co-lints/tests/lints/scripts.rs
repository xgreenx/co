//! What the checks of TypeScript and JavaScript find, and what they leave alone.

use std::{
    cell::Cell,
    collections::BTreeSet,
    ops::Range,
};

use co_lints::{
    Declared,
    Edited,
    Find,
    Holder,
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
/// the one before it; go into the name before a long argument on one line; give a part of a function; or call a function one of its
/// own that only hands others on.
#[test]
fn a_line_is_held_by_the_largest_part_of_its_statement_that_fits() {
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
    let whole = |lines| Some(Holder::Whole(lines));
    let long = |lines| Some(Holder::Long(lines));
    for (most, held) in [
        (
            99,
            vec![
                (1, whole(1..3)),
                (2, whole(2..3)),
                (3, None),
                (4, whole(4..10)),
                (8, whole(6..10)),
                (11, whole(11..17)),
                (13, whole(11..17)),
                (17, whole(17..18)),
                (18, None),
            ],
        ),
        (
            2,
            vec![
                (4, long(4..10)),
                (6, long(6..10)),
                (8, whole(8..9)),
                (11, long(11..17)),
                (13, whole(12..16)),
                (14, whole(12..16)),
            ],
        ),
    ] {
        let fits = |lines: &Range<usize>| lines.len() <= most;
        for (line, holder) in &held {
            let alone = script.around(&[*line], fits);
            assert_eq!(alone.first(), Some(holder), "{line}");
        }
        // Together, in any order and twice, they are held as each alone is.
        let twice = held.iter().rev().chain(&held).cloned();
        let (lines, holders): (Vec<usize>, Vec<_>) = twice.unzip();
        assert_eq!(script.around(&lines, fits), holders, "{most}");
    }
}

/// Break: begin at the top again for each line, those of a comment above a statement among them.
#[test]
fn the_lines_of_a_text_are_looked_at_in_one_pass() {
    let depth = 2_000;
    let text = format!("{}1{}", "[x,\n".repeat(depth), "\n]".repeat(depth));
    let script = Script::of("a.ts", &text).expect("it is read");
    let lines: Vec<usize> = (1..=2 * depth + 1).collect();
    let looks = Cell::new(0);
    let fits = |lines: &Range<usize>| {
        looks.set(looks.get() + 1);
        lines.len() < 10
    };
    let around = script.around(&lines, fits);
    assert!(around.iter().all(Option::is_some));
    assert!(looks.get() < 10 * lines.len(), "{}", looks.get());

    let above = 1_000;
    let text = format!(
        "{}const FARES = [\n{}];\n",
        "// Each week.\n".repeat(above),
        "  1,\n".repeat(20)
    );
    let script = Script::of("a.ts", &text).expect("it is read");
    let lines: Vec<usize> = (1..=above + 2).collect();
    looks.set(0);
    let around = script.around(&lines, fits);
    let last = above + 23;
    assert_eq!(around.first(), Some(&Some(Holder::Long(1..last))));
    assert_eq!(around.get(above - 1), Some(&Some(Holder::Long(1..last))));
    let below = [
        Holder::Long(above + 1..last),
        Holder::Whole(above + 2..above + 3),
    ];
    assert_eq!(around.get(above..), Some(&below.map(Some)[..]));
    assert!(looks.get() < 10, "{}", looks.get());
}

/// Breaks: give a comment to the statement below a blank line, or one that stands alone lines of its own.
#[test]
fn the_statements_at_the_top_have_their_lines() {
    let text = "// Alone.\n\n// Its own.\nconst a = 1;\nfunction b() {\n  c();\n}\n";
    let script = Script::of("a.ts", text).expect("it is read");
    assert_eq!(script.lines(), [3..5, 5..8]);
}

/// Breaks: end a function at a bracket within it or in a text or a comment; take a variable for one; or lose what stands behind a
/// contract.
#[test]
fn the_declarations_of_a_contract_have_their_lines() {
    let text = "pragma solidity ^0.8.0;\nimport {A} from \"a.sol\";\n\n/// Shop.\ncontract Shop is A {\n    using {f} for uint256;\n    \
                mapping(address => uint256) paid;\n\n    struct One {\n        uint256 a;\n    }\n    /// Pays.\n    function pay(\n        \
                uint256 a\n    ) external {\n        // }\n        if (a > 0) { say(\"}\"); }\n    }\n    function open() external;\n}\n\n\
                function f(uint256 a) pure {\n}\n";
    let Declared(lines) = Declared::of(text);
    assert_eq!(lines, [4..6, 9..12, 12..19, 19..20, 22..24]);
}
