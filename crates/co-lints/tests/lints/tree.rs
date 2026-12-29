//! What the lints over a whole repository find in a change.

use std::{
    collections::BTreeMap,
    sync::Arc,
};

use co_core::{
    Done,
    RunError,
};
use co_lints::{
    Answers,
    Bounds,
    Edited,
    Found,
    OverTree,
    Reader,
    Sides,
};

/// Reads in this process.
struct Here;

impl Answers for Here {
    fn answer(&self, files: Vec<u8>) -> Result<Done, RunError> {
        let mut stdout = Vec::new();
        Sides::answer(files.as_slice(), &mut stdout).expect("it is read");
        Ok(Done {
            program: "here".to_owned(),
            code: Some(0),
            signal: None,
            stdout,
            stderr: Vec::new(),
        })
    }
}

/// A file with its text before and after a change.
type File<'c> = (&'c str, Option<&'c str>, Option<&'c str>);

/// What the lint `named` finds where the change edits `changed` beside the files `rest`: `file:line: what` of each.
fn found(named: &str, changed: &[File<'_>], rest: &[(&str, &str)]) -> Vec<String> {
    let finds = finds(named, changed, rest);
    finds.iter().map(ToString::to_string).collect()
}

/// The same finds, each with what it is known by.
fn finds(named: &str, changed: &[File<'_>], rest: &[(&str, &str)]) -> Vec<Found> {
    finds_beside(named, changed, rest, (&[], Bounds::default()))
}

/// The same, where a program writes the files `made` and the lints ask within the `bounds`.
fn finds_beside(
    named: &str,
    changed: &[File<'_>],
    rest: &[(&str, &str)],
    (made, bounds): (&[&str], Bounds),
) -> Vec<Found> {
    let edited: Vec<Edited<'_>> = changed
        .iter()
        .map(|&(path, before, after)| Edited {
            path,
            before,
            after,
            below: &[],
        })
        .collect();
    let after = changed
        .iter()
        .filter_map(|(path, _, after)| Some((*path, (*after)?)));
    let files: BTreeMap<String, String> = after
        .chain(rest.iter().copied())
        .map(|(path, text)| (path.to_owned(), text.to_owned()))
        .collect();
    let over = OverTree {
        lints: [named.to_owned().try_into().expect("a lint's name")].into(),
        bounds,
        made: made.iter().map(|file| (*file).to_owned()).collect(),
    };
    let reader = Reader(Arc::new(Here));
    reader.over_tree(&over, &edited, files).expect("it is read")
}

const COPIED: &str = "copied-block";
const UNTESTED: &str = "untested-solidity";

/// Ten lines of code, over sixty words, that begin with `head`.
fn block(head: &str) -> String {
    let lines =
        (0..8).map(|n| format!("  total += price(rows[{n}], {n}) * share.of({n});\n"));
    format!("{head}\n{}}}\n", lines.collect::<String>())
}

/// Break: take a long copy for told where a shorter one that begins it was told in an earlier file.
#[test]
fn a_long_copy_is_told_beside_a_short_one_that_begins_it() {
    let (head, tail) = (block("head {"), block("tail {").replace("share", "part"));
    let whole = format!("{head}{tail}");
    let short = format!("{head}last();\n");
    let changed = [("a.ts", None, Some(&*short)), ("b.ts", None, Some(&*whole))];
    assert_eq!(
        found(COPIED, &changed, &[("d.ts", &whole)]),
        [
            "a.ts:1: 10 lines stand at b.ts:1 and d.ts:1 too",
            "b.ts:1: 20 lines stand at d.ts:1 too"
        ]
    );
}

/// Breaks: look at one language alone; or name the place that stood, not the one that is new.
#[test]
fn a_block_that_stands_elsewhere_is_named_in_each_language() {
    for ending in ["ts", "tsx", "mjs", "sol"] {
        let (old, new) = (block("old {"), format!("first\n\n{}", block("new {")));
        let (there, here) = (format!("there.{ending}"), format!("here.{ending}"));
        assert_eq!(
            found(COPIED, &[(&here, None, Some(&new))], &[(&there, &old)]),
            [format!("{here}:3: 10 lines stand at {there}:1 too")]
        );
    }
}

/// Breaks: compare runs of the usual number of words where another one is set; or take the time of a number that no file
/// reaches.
#[test]
fn a_copy_has_at_least_the_set_number_of_words() {
    let (old, new) = (block("same {"), block("same {"));
    let count = |words| {
        let bounds = Bounds {
            words,
            ..Bounds::default()
        };
        let changed = [("here.ts", None, Some(new.as_str()))];
        finds_beside(COPIED, &changed, &[("there.ts", &old)], (&[], bounds)).len()
    };
    assert_eq!([50, 60, 400, usize::MAX].map(count), [1, 1, 0, 0]);
}

/// Breaks: name copies that stood before, in a file that the change touches elsewhere; or a block that the change moves.
#[test]
fn a_copy_that_stood_and_a_block_that_moves_are_no_finds() {
    let (block, line) = (block("same {"), "next();\n");
    let edited = format!("{block}{line}");
    assert_eq!(
        found(
            COPIED,
            &[("here.ts", Some(&block), Some(&edited))],
            &[("there.ts", &block)]
        ),
        [""; 0]
    );
    assert_eq!(
        found(
            COPIED,
            &[
                ("from.ts", Some(&edited), Some(line)),
                ("to.ts", None, Some(&block)),
            ],
            &[]
        ),
        [""; 0]
    );
}

/// Break: take a block for new that a formatter broke into other lines.
#[test]
fn a_block_that_is_formatted_anew_is_no_find() {
    let old = block("same {");
    let new = old.replace(", ", ",\n    ").replace(") *", ",\n  ) *");
    assert_ne!(old, new);
    let changed = [("here.ts", Some(&*old), Some(&*new))];
    assert_eq!(found(COPIED, &changed, &[("there.ts", &old)]), [""; 0]);
    let both = format!("{new}{new}");
    let changed = [("here.ts", Some(&*old), Some(&*both))];
    assert_eq!(found(COPIED, &changed, &[]).len(), 1, "a second one is new");
}

/// Breaks: name one of the places alone, a place inside the block itself, or the block's own; or name those in its own file
/// first.
#[test]
fn a_block_is_named_with_each_place_where_it_stands() {
    let block = block("same {");
    let here = format!("{block}first +\n{block}");
    let later = format!("later -\n{block}");
    assert_eq!(
        found(
            COPIED,
            &[("b.ts", Some(&*format!("{block}first +\n")), Some(&*here))],
            &[("a.ts", &block), ("c.ts", &later)]
        ),
        ["b.ts:12: 10 lines stand at a.ts:1, c.ts:2 and b.ts:1 too"]
    );
}

/// Breaks: ask once for each block that two files share, or for one that lies in another; or leave out where one of them stands.
#[test]
fn two_files_that_share_several_blocks_are_one_question() {
    let blocks = |between: &str| {
        let (one, two) = (block("one {"), block("two {").replace("share", "part"));
        format!("{one}{between}\n{two}last();\n{two}")
    };
    let (here, there) = (blocks("here()"), blocks("there()"));
    let finds = found(COPIED, &[("a.ts", None, Some(&here))], &[("b.ts", &there)]);
    assert_eq!(
        finds,
        [
            "a.ts:11: 22 lines stand at b.ts:11 too; 10 from line 1 at b.ts:1; 10 from line 12 at b.ts:12, b.ts:23 and \
             a.ts:23"
        ]
    );
    let inner = block("two {").replace("share", "part");
    let stood = [("b.ts", &*there), ("c.ts", &*inner)];
    assert_eq!(
        found(COPIED, &[("a.ts", None, Some(&here))], &stood),
        [
            "a.ts:11: 22 lines stand at b.ts:11 too; 10 from line 1 at b.ts:1; 10 from line 12 at b.ts:12, b.ts:23, \
             c.ts:1 and a.ts:23"
        ],
        "one that stands in a third file too"
    );
}

/// The third file's copy is another one, which the first find does not hold. Breaks: ask in each of the two files that a
/// change adds; or take a copy for told because its file has another one that is.
#[test]
fn a_copy_in_two_new_files_is_one_question() {
    let (one, two) = (block("one {"), block("two {").replace("share", "part"));
    let changed = [("a.ts", None, Some(&*one)), ("b.ts", None, Some(&*one))];
    assert_eq!(
        found(COPIED, &changed, &[]),
        ["a.ts:1: 10 lines stand at b.ts:1 too"]
    );
    let both = format!("{one}last();\n{two}");
    let changed = [("a.ts", None, Some(&*one)), ("b.ts", None, Some(&*both))];
    assert_eq!(
        found(COPIED, &changed, &[("c.ts", &two)]),
        [
            "a.ts:1: 10 lines stand at b.ts:1 too",
            "b.ts:12: 10 lines stand at c.ts:1 too"
        ]
    );
}

/// Breaks: ask about a copy that a program writes; or pass over one of it that a person writes.
#[test]
fn a_file_that_a_program_writes_is_a_place_of_a_copy_alone() {
    let (one, two) = (block("one {"), block("two {"));
    let twice = format!("{one}last();\n{two}");
    let changed = [("a.ts", None, Some(&*twice)), ("b.ts", None, Some(&*one))];
    let of = |made: &[&str]| -> Vec<String> {
        let finds = finds_beside(COPIED, &changed, &[], (made, Bounds::default()));
        finds.iter().map(ToString::to_string).collect()
    };
    assert_eq!(of(&["a.ts"]), ["b.ts:1: 10 lines stand at a.ts:1 too"]);
    assert_eq!(of(&["a.ts", "b.ts"]), [""; 0]);
}

/// Breaks: know a copy by its words, so that an edit of them in both places asks anew; or leave out one of the files, so that
/// another one with the same block goes unasked.
#[test]
fn an_answer_to_a_copy_holds_while_the_same_files_have_it() {
    let (block, edited) = (block("same {"), block("other {"));
    let key = |text: &str, rest: &[&str]| {
        let rest: Vec<(&str, &str)> = rest.iter().map(|file| (*file, text)).collect();
        let found = finds(COPIED, &[("here.ts", None, Some(text))], &rest);
        let keys: Vec<String> = found.into_iter().map(|one| one.find.key).collect();
        keys.join(", ")
    };
    assert_eq!(key(&block, &["a.ts"]), "copy of a.ts");
    assert_eq!(key(&edited, &["a.ts"]), key(&block, &["a.ts"]));
    let both = key(&block, &["a.ts", "b.ts"]);
    assert_eq!(key(&edited, &["a.ts", "b.ts"]), both);
    assert_ne!(both, key(&block, &["a.ts"]));
    assert_ne!(both, key(&block, &["a.ts", "c.ts"]));
}

/// Breaks: compare languages with each other; count the lines that name what a file uses; or read a generated file.
#[test]
fn what_only_looks_alike_is_no_copy() {
    let text = block("same {");
    let lines = (0..30).map(|n| format!("    part{n},\n"));
    let uses = format!("import {{\n{}}} from './it';\n", lines.collect::<String>());
    let made = format!("// Code generated by a program. DO NOT EDIT.\n{text}");
    for (here, there, new, stood) in [
        ("here.sol", "there.ts", &text, &text),
        ("here.ts", "there.ts", &uses, &uses),
        ("here.ts", "there.ts", &made, &text),
        ("here.md", "there.md", &text, &text),
    ] {
        let finds = found(COPIED, &[(here, None, Some(new))], &[(there, stood)]);
        assert_eq!(finds, [""; 0], "{here} and {there}");
    }
}

/// Breaks: take `import.meta` for a line that names what a file uses; or a constant for what a generated file says of
/// itself.
#[test]
fn what_only_looks_like_an_import_or_a_generated_file_is_compared() {
    for head in ["import.meta.env {", "const MARK = `do not edit` {"] {
        let text = block(head);
        let changed = [("here.ts", None, Some(&*text))];
        assert_eq!(
            found(COPIED, &changed, &[("there.ts", &text)]),
            ["here.ts:1: 10 lines stand at there.ts:1 too"],
            "{head}"
        );
    }
}

/// Breaks: cut a comment or a text in quotes wrong, and the block after it differs from the one that stood.
#[test]
fn comments_and_quotes_do_not_hide_a_copy() {
    let block = block("same {");
    for (ending, before) in [
        ("ts", "const a = /\"/; // it's\nconst b = `one\n\"two`;\n"),
        ("sol", "// it's\nstring a = \"\\\"\"; /* \" */\n"),
    ] {
        let (here, there) = (format!("here.{ending}"), format!("there.{ending}"));
        let new = format!("{before}{block}");
        let found = found(COPIED, &[(&here, None, Some(&new))], &[(&there, &block)]);
        let line = before.lines().count() + 1;
        assert_eq!(
            found,
            [format!("{here}:{line}: 10 lines stand at {there}:1 too")]
        );
    }
}

const GATE: &str = "contracts/Gate.sol";
const TEST: &str = "contracts/test/Gate.t.sol";

/// Breaks: ask of an error that a test names, also inside a text; or take a name in a comment for a test.
#[test]
fn an_error_and_a_contract_that_no_test_names_are_found() {
    let gate =
        "error Closed(uint256 at);\nerror Shut();\nerror Late();\ncontract Gate {\n}\n";
    let test = "contract GateTest {\n // Late\n  bytes4 a = Gate.Closed.selector;\n string b = \"Shut()\";\n}\n";
    let gated = [(GATE, None, Some(gate))];
    assert_eq!(
        found(UNTESTED, &gated, &[(TEST, test)]),
        ["contracts/Gate.sol:3: no test names the error `Late`"]
    );
    assert_eq!(
        found(UNTESTED, &gated, &[]).last().map(String::as_str),
        Some("contracts/Gate.sol:4: no test names the contract `Gate`")
    );
}

/// Breaks: ask of what stood before the change, was moved by it, stands in for another, is a library's, or is no
/// contract that a test makes.
#[test]
fn what_stood_before_and_what_others_test_is_not_asked_about() {
    let closed = "error Closed();\n";
    let more = "error Closed();\nabstract contract Base {}\nlibrary Sums {}\ninterface Gated {}\n";
    for changed in [
        vec![(GATE, Some(closed), Some(more))],
        vec![
            (GATE, Some(closed), None),
            ("contracts/Door.sol", None, Some(closed)),
        ],
        vec![(
            TEST,
            None,
            Some("error Odd();\ncontract GateTest is Test {}\n"),
        )],
        vec![(
            GATE,
            None,
            Some("// Made by a program. Do not edit.\nerror Odd();\n"),
        )],
        vec![(
            "script/Gate.s.sol",
            None,
            Some("contract Deploy is Script {}\n"),
        )],
        vec![("contracts/mocks/Coin.sol", None, Some("contract Coin {}\n"))],
        vec![("lib/sums/Sums.sol", None, Some("contract Sums {}\n"))],
    ] {
        assert_eq!(found(UNTESTED, &changed, &[]), [""; 0], "{changed:?}");
    }
}

/// Breaks: take a script that deploys a contract for its test; or know tests by their folder alone.
#[test]
fn a_test_in_another_language_names_a_contract_and_a_script_does_not() {
    let gated = [(GATE, None, Some("contract Gate {}\n"))];
    let names = "deploy('Gate');\n";
    let asks = ["contracts/Gate.sol:1: no test names the contract `Gate`"];
    assert_eq!(
        found(UNTESTED, &gated, &[("scripts/build.mjs", names)]),
        asks
    );
    assert_eq!(
        found(UNTESTED, &gated, &[("src/calls.test.ts", names)]),
        [""; 0]
    );
}

/// Break: hand the lint of a project's scripts not what stood before the change.
#[test]
fn a_change_is_asked_what_it_writes_twice() {
    let changed = [("b.ts", None, Some("const ink = '#123ABC';"))];
    let rest = [("a.ts", "export const a = '#123ABC';")];
    assert_eq!(
        found("value-written-twice", &changed, &rest),
        ["b.ts:1: `ink` is '#123ABC', and so is `a` at a.ts:1"]
    );
}
