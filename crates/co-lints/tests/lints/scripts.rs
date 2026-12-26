//! What the checks of TypeScript and JavaScript find, and what they leave alone.

use std::collections::BTreeSet;

use co_core::Globs;
use co_lints::{
    Edited,
    Find,
    Found,
    Lint,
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

/// What the lint of branches finds in a file that was `before` and is `after`, each as `line says`.
fn chains(before: Option<&str>, after: &str) -> Vec<String> {
    let file = Edited {
        path: "a.ts",
        before,
        after: Some(after),
    };
    let (found, unread) = Lint::in_file(Lint::ALL.iter(), &file);
    assert_eq!(unread, None);
    let of_branches = |found: &&Found| found.lint.as_str() == "branches-on-one-value";
    let told = |Found { find, .. }: &Found| format!("{} {}", find.line, find.says);
    found.iter().filter(of_branches).map(told).collect()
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
        })
        .collect();
    let project = Project::of(after.iter().copied());
    let before = project.before(&changed);
    (project, before)
}

/// What nobody uses since `before` became `after`, where programs start in `main.ts` and the tests.
fn unused(before: &[(&str, &str)], after: &[(&str, &str)]) -> Vec<String> {
    let entries = ["main.ts", "tests/**"].map(str::to_owned).to_vec();
    let entries = Globs::new(entries).expect("they are patterns");
    let (after, before) = sides(before, after);
    after.newly_unused(&before, &entries).told()
}

/// The values that stand twice since `before` became `after`.
fn doubles(before: &[(&str, &str)], after: &[(&str, &str)]) -> Vec<String> {
    let (after, before) = sides(before, after);
    after.new_doubles(&before).told()
}

/// Break: count two as a chain; or read one of the three forms not at all.
#[test]
fn three_branches_on_one_value_are_named_in_each_form() {
    let nested = "function f(e) {\n  if (e.kind === 'a') return 1;\n  else if (e.kind === 'b') return 2;\n  else if (e.kind === 'c') return 3;\n}";
    assert_eq!(chains(None, nested), ["2 3 branches on `e.kind`"]);
    let beside = "if (kind === 'a') go(1);\n// the next\nif (kind === 'b' || kind === 'c') go(2);\nif (kind == 4) go(3);";
    assert_eq!(chains(None, beside), ["1 3 branches on `kind`"]);
    let asked = "const n =\n  k === 'a' ? 1 : k === 'b' ? 2 : k === 'c' ? 3 : 4;";
    assert_eq!(chains(None, asked), ["2 3 branches on `k`"]);
    let two = "if (kind === 'a') go(1); else if (kind === 'b') go(2); else go(3);";
    assert_eq!(chains(None, two), Vec::<String>::new());
}

/// Break: take branches on several values for one chain, a comparison with another name for one with a value, or branches
/// that something stands between.
#[test]
fn branches_that_no_table_could_say_are_left_alone() {
    let several = "if (a === 1) go(1); else if (b === 2) go(2); else if (c === 3) go(3);";
    let names = "if (a === x) go(1);\nif (a === y) go(2);\nif (a === z) go(3);";
    let apart =
        "if (a === 1) go(1);\nif (a === 2) go(2);\na = next();\nif (a === 3) go(3);";
    let more = "if (a === 1 && b) go(1);\nif (a === 2) go(2);\nif (a === 3) go(3);";
    for text in [several, names, apart, more] {
        assert_eq!(chains(None, text), Vec::<String>::new(), "{text}");
    }
}

/// Break: ask about a chain that stood before; or say nothing of one that grew.
#[test]
fn a_chain_that_stood_is_not_asked_about_until_it_grows() {
    let three = "if (k === 1) go(1);\nif (k === 2) go(2);\nif (k === 3) go(3);";
    let moved = format!("start();\n{three}");
    assert_eq!(chains(Some(three), &moved), Vec::<String>::new());
    let four = format!("{three}\nif (k === 4) go(4);");
    assert_eq!(chains(Some(three), &four), ["1 4 branches on `k`"]);
}

/// Breaks: ask about a chain that lost a branch; or let a new short one stand for the long one that stood.
#[test]
fn a_chain_that_lost_a_branch_is_not_asked_about() {
    let three = "if (k === 1) go(1);\nif (k === 2) go(2);\nif (k === 3) go(3);";
    let four = format!("{three}\nif (k === 4) go(4);");
    assert_eq!(chains(Some(&four), three), Vec::<String>::new());
    let both = format!("{three}\nstart();\n{four}");
    assert_eq!(chains(Some(&four), &both), ["1 3 branches on `k`"]);
}

/// Break: leave the parser's own stack to the text, or drop the whole file for one mistake in it.
#[test]
fn a_text_that_nests_deep_ends_nothing_and_a_broken_one_gives_the_rest() {
    let deep = format!("{}1{}", "(".repeat(100_000), ")".repeat(100_000));
    let deep = Script::of("a.ts", &deep).expect("it is read");
    assert!(deep.nodes().count() > 100_000);
    let broken =
        "const = ;\nif (k === 1) go(1);\nif (k === 2) go(2);\nif (k === 3) go(3);";
    assert_eq!(chains(None, broken), ["2 3 branches on `k`"]);
}

/// Break: name what is imported, what an entry file gives, or a function that its own file uses as if nobody did.
#[test]
fn what_nobody_uses_is_named_and_what_somebody_does_is_not() {
    let main = "import { used } from './lib.js';\nexport const main = used();";
    let lib = "export function used() { return own() }\nexport const own = () => 1;\nexport function left() {}\nexport type Shape = { a: 1 };";
    assert_eq!(
        unused(&[], &[("main.ts", main), ("lib.ts", lib)]),
        [
            "lib.ts:2 nobody imports `own`, which this file alone uses",
            "lib.ts:3 nobody uses `left`",
            "lib.ts:4 nobody uses `Shape`",
        ]
    );
}

/// Breaks: miss an import under another name, one of all names, one that a call makes late, a file that a text names as one
/// beside it, a file that gives on what another
/// holds, a name asked of a package, or a name that a text alone says.
#[test]
fn each_way_to_use_a_name_counts() {
    let files = [
        (
            "main.ts",
            "import { a as b } from './a';\nimport * as all from './all';\nconst late = () => import('./late');\nexport * from './given';\nimport { packed } from '@acme/lib';\nwindow['said']();\nnew URL('beside.js', import.meta.url);",
        ),
        ("a.ts", "export const a = [];"),
        ("beside.js", "export const beside = [];"),
        ("all.ts", "export const one = [];"),
        ("late.ts", "export const two = [];"),
        ("given.ts", "export { deep } from './deep';"),
        ("deep.ts", "const deep = [];\nexport { deep };"),
        ("tests/t.ts", "import './packed'"),
        ("packed.ts", "export const packed = [];"),
        (
            "tests/u.ts",
            "import {} from '../packed';\nimport {} from '../said';",
        ),
        ("said.ts", "export function said() {}"),
    ];
    assert_eq!(unused(&[], &files), Vec::<String>::new());
}

/// Breaks: take a file that an alias of a folder names, by `@/` or `~/`, with or without its ending, or by its folder's
/// `index`, for one that no entry leads to.
#[test]
fn a_file_that_an_alias_names_is_used() {
    let files = [
        (
            "main.ts",
            "import { used } from '@/lib/used';\nimport '~/lib/late.js';\nimport { kit } from '@/kit';\nexport const main = used(kit);",
        ),
        (
            "src/lib/used.ts",
            "export const used = (kit: number) => kit;",
        ),
        ("src/lib/late.ts", "console.log('late');"),
        ("src/kit/index.ts", "export const kit = 1;"),
        ("src/lib/left.ts", "export const left = [];"),
    ];
    assert_eq!(
        unused(&[], &files),
        ["src/lib/left.ts:1 no entry file leads to this file"]
    );
}

/// Breaks: ask about what nobody used before the change either; or miss what the change leaves behind in a file that it does
/// not touch, and a file that no entry leads to any more.
#[test]
fn a_change_is_asked_about_what_it_leaves_behind_alone() {
    let lib = ("lib.ts", "export const old = [];\nexport const kept = [];");
    let gone = ("gone.ts", "export const g = [];");
    let before = [
        ("main.ts", "import { kept } from './lib';\nimport './gone';"),
        lib,
        gone,
    ];
    let after = [("main.ts", "import './lib';"), lib, gone];
    assert_eq!(
        unused(&before, &after),
        [
            "gone.ts:1 no entry file leads to this file",
            "lib.ts:2 nobody uses `kept`",
        ]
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
