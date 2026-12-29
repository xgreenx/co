//! What the lints of contracts say of small ones, each beside a twin that is right as it stands, from the tree that solc
//! printed of `solidity/`.

use crate::{
    code::write,
    compiled::Outcome,
    contracts::Clone,
    scriptlints::Place,
    versions::fault,
};
use co_callers::{
    Asked,
    Find,
    Index,
    Shelf,
    Whose,
};
use co_core::System;
use std::collections::BTreeSet;

const TREES: &str = include_str!("solidity/trees.json");
/// The same of [`PLAIN`], which solc only parsed.
const PARSED: &str = include_str!("solidity/parsed.json");
const NEAR: (&str, &str) = ("src/Near.sol", include_str!("solidity/src/Near.sol"));

/// What the lints find that need no types, with the lint of each.
const PLAIN: [(&str, &str); 5] = [
    (
        "src/Branches.sol",
        include_str!("solidity/src/Branches.sol"),
    ),
    ("src/Copies.sol", include_str!("solidity/src/Copies.sol")),
    ("src/Doubles.sol", include_str!("solidity/src/Doubles.sol")),
    ("src/Loops.sol", include_str!("solidity/src/Loops.sol")),
    NEAR,
];

/// Its clone, and the commits of a project before and after [`PLAIN`] was added to it, whose compiler finds a fault in each of `faulty`.
fn plain_with(faulty: &[&str]) -> (Clone, Index, Index) {
    let clone = Clone::new();
    let faults: Vec<(String, String)> = faulty
        .iter()
        .map(|file| {
            (
                format!("\"{file}\""),
                fault(Some(file), "Undeclared identifier."),
            )
        })
        .collect();
    let faults = faults
        .iter()
        .map(|(file, fault)| (file.as_str(), fault.as_str()));
    let unless: Vec<_> = [("\"stopAfter\":\"parsing\"", PARSED)]
        .into_iter()
        .chain(faults)
        .collect();
    clone.answers("0.8.33", TREES, &unless);
    let read = |files: &[(&str, &str)]| {
        let commit = clone.holding(files);
        clone.read(&commit).expect("an index")
    };
    let (before, after) = (read(&[("src/Bare.sol", "")]), read(&PLAIN));
    (clone, before, after)
}

/// What [`PLAIN`] brings by the lints that need no types.
fn found_with(faulty: &[&str]) -> Vec<Find> {
    let (_, before, after) = plain_with(faulty);
    let touched = PLAIN.map(|(path, _)| format!("chain/{path}"));
    let touched = touched.iter().map(String::as_str).collect();
    let mut finds = after.brings(&before, &touched).expect("the lints looked");
    let needs_types = ["open-list-loop", "unused-code"];
    finds.retain(|find| !needs_types.contains(&find.lint.as_str()));
    finds.sort_unstable();
    finds
}

/// Breaks: have a lint that needs no types ask the compiled tree for one; pass over a contract that solc refuses; keep a
/// block in one that compiles from another that does not; or name a place twice.
#[test]
fn the_same_is_found_where_the_contracts_do_not_compile() {
    let compiled = found_with(&[]);
    let lints: BTreeSet<&str> = compiled.iter().map(|find| find.lint.as_str()).collect();
    let all = [
        "copied-block",
        "loop-in-loop",
        "repeated-branches",
        "value-written-twice",
    ];
    assert_eq!(lints, all.into());
    assert!(compiled.iter().any(|find| find.key == "Seeds::SEED"));
    let all = PLAIN.map(|(path, _)| path);
    for faulty in [&all[..], &["src/Near.sol"]] {
        assert_eq!(found_with(faulty), compiled, "{faulty:?}");
    }
}

/// Breaks: take a contract that was only parsed for one that a compiler read; or say nothing of the fault.
#[test]
fn a_contract_that_was_only_parsed_is_told_as_unread() {
    let (_, _, index) = plain_with(&["src/Near.sol"]);
    let index = String::from_utf8(index.written().expect("it writes")).expect("text");
    let said = "The contracts in `chain/src/Near.sol` were not read";
    assert!(index.contains(said), "{index}");
    assert!(
        index.contains(r#""parsed":["chain/src/Near.sol"]"#),
        "{index}"
    );
}

/// Breaks: say that a change adds no guard where its contracts were only parsed.
#[test]
fn contracts_that_were_only_parsed_tell_no_guards() -> Outcome {
    let all = PLAIN.map(|(path, _)| path);
    for (faulty, is_known) in [(&all[..], false), (&[], true)] {
        let (clone, before, after) = plain_with(faulty);
        let kept = tempfile::tempdir()?;
        let shelf = Shelf::of(kept.path(), &"acme/vaults".parse()?);
        for index in [&before, &after] {
            shelf.keep(index, None)?;
        }
        let asked = Asked {
            clone: clone.folder.path(),
            base: before.commit().clone(),
            head: after.commit().clone(),
        };
        let switched = shelf.switched(&asked, &System::default())?;
        assert_eq!(switched.is_some(), is_known, "{faulty:?}");
    }
    Ok(())
}

/// What a change brings that adds the file `path` with `text`, by line: the lint and the names that it is about.
fn brought(file: (&str, &str)) -> Vec<String> {
    brought_beside(&[], file)
}

/// The same where the files `there` stand already.
fn brought_beside(there: &[(&str, &str)], file: (&str, &str)) -> Vec<String> {
    let lines: Vec<&str> = file.1.lines().collect();
    finds(there, file)
        .iter()
        .map(|find| {
            let line = lines[find.line as usize - 1].trim();
            format!("{} {} | {line}", find.lint, find.key)
        })
        .collect()
}

/// What a change finds that adds the file `path` with `text` where the files `there` stand already, by line.
fn finds(there: &[(&str, &str)], (path, text): (&str, &str)) -> Vec<Find> {
    let clone = Clone::printing(TREES);
    let there = [&[("src/Bare.sol", "")], there].concat();
    let read = |files: &[(&str, &str)]| {
        let commit = clone.holding(files);
        clone.read(&commit).expect("an index")
    };
    let (before, after) = (read(&there), read(&[&there[..], &[(path, text)]].concat()));
    let touched = format!("chain/{path}");
    let finds = after.brings(&before, &BTreeSet::from([touched.as_str()]));
    let mut finds = finds.expect("the lints looked");
    finds.sort_by_key(|find| find.line);
    finds
}

/// Breaks: name branches that stand once, twice in one function alone, or two in a row, one that asks about two values
/// left out; or miss the same ones side by side and behind an `else`, or in another order; those joined by `||`; or a case
/// that stands left, is a member of an enum, a library's constant or is written out. Or take a variable for the constant
/// that has its name elsewhere; or look past the contract's own constant for one of that name.
#[test]
fn branches_that_two_functions_repeat_are_named_in_both() {
    let finds = brought((
        "src/Branches.sol",
        include_str!("solidity/src/Branches.sol"),
    ));
    assert_eq!(
        finds,
        [
            "repeated-branches Harbour::crew:3 | if (ship == FERRY) return 12;",
            "repeated-branches Harbour::berth:3 | if (kind == BARGE) {",
            "repeated-branches Moorings::add:3 | if (kind == BUOY) {",
            "repeated-branches Moorings::has:3 | if (kind == BUOY) return buoys[at];",
            "repeated-branches Berths::fee:3 | if (kind == Kind.Quay) return 51;",
            "repeated-branches Berths::depth:4 | if (kind == Kind.Raft) return 61;",
            "repeated-branches Tides::height:3 | if (hour == 6) return 81;",
            "repeated-branches Tides::speed:3 | if (at == 6) return 91;",
            "repeated-branches Lights::range:3 | if (sign == Signs.RED) return 121;",
            "repeated-branches Lights::period:3 | if (sign == Signs.WHITE) return 131;",
            "repeated-branches Pennants::height:3 | if (hue == RED) return 181;",
            "repeated-branches Pennants::width:3 | if (hue == RED) return 191;",
        ]
    );
}

/// Breaks: name the ways of a token, which move the amount the other way round; one copy without the others, or one place of
/// several alone; or miss one that gives two of its variables one name, or writes a type in short.
#[test]
fn a_body_that_stands_again_is_named_at_each_place() {
    let copies = ("src/Copies.sol", include_str!("solidity/src/Copies.sol"));
    assert_eq!(
        brought(copies),
        [
            "copied-block Vault::take | function take(uint256 amount) external {",
            "copied-block Vault::burn | function burn(uint256 value) external {",
            "copied-block Chest::spend | function spend(uint256 sum) external {",
            "copied-block Sums::sums | function sums(uint256[] calldata list) external pure returns (uint sum) {",
            "copied-block Sums::totals | function totals(uint256[] calldata rows) external pure returns (uint256 total) {",
        ]
    );
    let finds = finds(&[], copies);
    assert_eq!(
        finds.first().map(|find| find.says.as_str()),
        Some(
            "`Vault::take` does what `Vault::burn` does at chain/src/Copies.sol:25 and `Chest::spend` does at \
             chain/src/Copies.sol:47"
        )
    );
}

/// Break: leave out of a body the type of a cast or of what it takes, where a list lies, which variable it counts by, the bytes of a text, the side of a `++`, what assembly does, or which value
/// of several is taken.
#[test]
fn bodies_that_look_alike_and_do_something_else_are_no_copies() {
    assert_eq!(brought(NEAR), [""; 0]);
}

/// Breaks: name two numbers that are equal by chance, a byte or two letters, or a value that is worked out of another; or miss one hash under two
/// names, or a number that has its name in two contracts.
#[test]
fn a_constant_with_the_value_of_another_is_named_at_both_places() {
    let finds = brought(("src/Doubles.sol", include_str!("solidity/src/Doubles.sol")));
    assert_eq!(
        finds,
        [
            "value-written-twice Fees::WHOLE | uint256 internal constant WHOLE = 10_000;",
            "value-written-twice Tips::_WHOLE | uint256 internal constant _WHOLE = 10_000;",
            "value-written-twice Roles::KEEPER | bytes32 internal constant KEEPER = keccak256(\"shop.keeper\");",
            "value-written-twice Doors::OPENER | bytes32 internal constant OPENER = keccak256(\"shop.keeper\");",
        ]
    );
}

/// Breaks: name settings that nobody asks or sets together, or flags that each have a check or a branch of their own; or miss
/// two of which the first that holds answers.
#[test]
fn flags_that_are_set_against_each_other_are_one_state() {
    let finds = brought(("src/Flags.sol", include_str!("solidity/src/Flags.sol")));
    let names: Vec<&str> = finds
        .iter()
        .map(|find| find.split(" | ").next().unwrap_or_default())
        .collect();
    assert_eq!(
        names,
        [
            "flags-for-one-state ended paused started",
            "flags-for-one-state vote.canceled vote.executed",
        ]
    );
}

/// Breaks: name a walk over a list that the owner alone makes longer, over one that its caller fills for itself, over one
/// that only the constructor or an initializer fills, over one whose end the caller picks, or in a call that costs no gas; or a loop over a
/// list of each row, or one that moves the outer loop on.
#[test]
fn loops_that_others_make_longer_are_named_and_those_with_an_end_are_not() {
    let finds = brought(("src/Loops.sol", include_str!("solidity/src/Loops.sol")));
    let lints: Vec<&str> = finds
        .iter()
        .map(|find| find.split(' ').next().unwrap_or_default())
        .collect();
    assert_eq!(lints, ["open-list-loop", "loop-in-loop"], "{finds:?}");
}

/// Breaks: name what is reached by a sign, a `using`, a modifier, a base, an interface, as a value, or in assembly alone; or
/// what holds a place in storage, or an event that a library emits and the contract declares once more; or miss an error, an
/// event, a struct or a constant that nobody names.
#[test]
fn what_nobody_uses_is_named_and_what_is_reached_another_way_is_not() {
    let finds = brought(("src/Unused.sol", include_str!("solidity/src/Unused.sol")));
    let names: Vec<&str> = finds
        .iter()
        .map(|find| find.split(" | ").next().unwrap_or_default())
        .collect();
    assert_eq!(
        names,
        [
            "unused-code Used::GONE",
            "unused-code Used::Never",
            "unused-code Used::Forgotten",
            "unused-code Used::Lonely",
            "unused-code Used::_lost",
        ]
    );
}

/// Break: name an error that a test alone names.
#[test]
fn what_a_test_alone_uses_is_not_named() {
    let test = "import {Used} from \"../src/Unused.sol\";\ncontract UsedTest { bytes4 internal refused = Used.Never.selector; }\n";
    let unused = ("src/Unused.sol", include_str!("solidity/src/Unused.sol"));
    let never =
        |finds: Vec<String>| finds.iter().any(|find| find.contains("Used::Never"));
    assert!(never(brought(unused)));
    assert!(!never(brought_beside(&[("test/Used.t.sol", test)], unused)));
}

/// Breaks: name what a file of imports alone holds for others; or miss a name, or a second one for it, that a file imports
/// and never uses.
#[test]
fn a_name_that_a_file_imports_and_never_uses_is_named() {
    let there = [
        NEAR,
        ("src/Copies.sol", include_str!("solidity/src/Copies.sol")),
    ];
    let names = ("src/Names.sol", include_str!("solidity/src/Names.sol"));
    let takes = ("src/Takes.sol", include_str!("solidity/src/Takes.sol"));
    assert_eq!(brought_beside(&there, names), [""; 0]);
    let import = r#"import {Ledger, Vault as Safe} from "./Copies.sol";"#;
    assert_eq!(
        brought_beside(&there, takes),
        [
            format!("unused-code import Ledger | {import}"),
            format!("unused-code import Safe | {import}"),
        ]
    );
}

/// Break: read a file that a program made as one that a person can mend.
#[test]
fn what_a_program_made_is_not_judged() {
    let own = include_str!("solidity/src/Copies.sol");
    // As long as the line it replaces, so that the tree names the same places.
    let made = own.replace(
        "// SPDX-License-Identifier: MIT",
        "// This file is auto-generated.",
    );
    assert_ne!(made, own);
    assert_eq!(made.len(), own.len());
    assert_eq!(brought(("src/Copies.sol", &made)), [""; 0]);
}

/// Break: name what a file uses that was left out for want of what it imports.
#[test]
fn what_a_file_uses_that_was_not_read_is_not_named() {
    let unread = "import \"./None.sol\";\ncontract More is Used { function f() external { _lost(); } }\n";
    let finds = brought_beside(
        &[("src/More.sol", unread)],
        ("src/Unused.sol", include_str!("solidity/src/Unused.sol")),
    );
    assert!(!finds.is_empty());
    assert!(
        !finds.iter().any(|find| find.contains("_lost")),
        "{finds:?}"
    );
}

/// Breaks: tell what stood in a file that the side before did not read as brought by the change that reads it.
#[test]
fn what_a_file_held_that_was_not_read_before_is_not_new() {
    let unused = ("src/Unused.sol", include_str!("solidity/src/Unused.sol"));
    let late = format!("import \"./Late.sol\";\n{}", unused.1);
    let clone = Clone::printing(TREES);
    let read = |files: &[(&str, &str)]| {
        let commit = clone.holding(files);
        clone.read(&commit).expect("an index")
    };
    let after = read(&[unused, NEAR]);
    let told = |before: &[(&str, &str)], touched: &str| {
        let finds = after.brings(&read(before), &BTreeSet::from([touched]));
        finds.expect("the lints looked").len()
    };
    // One that is read: without any there is no index.
    let flags = ("src/Flags.sol", include_str!("solidity/src/Flags.sol"));
    let near = "chain/src/Near.sol";
    assert_eq!(
        told(&[flags, (unused.0, &late)], near),
        0,
        "it was left out"
    );
    assert!(
        told(&[flags], "chain/src/Unused.sol") > 0,
        "the change adds it"
    );
}

/// Breaks: lose the places or the guards of contracts where the part of another language comes first; or judge no contract
/// where the side before has none.
#[test]
fn the_first_contracts_beside_scripts_are_judged() -> Outcome {
    let clone = Clone::printing(TREES);
    let kept = tempfile::tempdir()?;
    let shelf = Shelf::of(kept.path(), &"acme/vaults".parse()?);
    let facts =
        r#"{"symbols": [], "files": [], "finds": [], "unread": [], "broken": []}"#;
    let place = Place::that_writes(facts)?;
    let scripts = [("package.json", "{}"), ("page.js", "export {}\n")];
    let read = |files: &[(&str, &str)]| -> Outcome<Index> {
        let commit = clone.holding(files);
        let machine = System::default();
        let index = clone.read_with(place.path(), Whose::Ours, &machine, &commit)?;
        shelf.keep(&index, None)?;
        Ok(index)
    };
    let base = read(&scripts)?;
    let unused = ("src/Unused.sol", include_str!("solidity/src/Unused.sol"));
    let head = read(&[&scripts[..], &[unused]].concat())?;
    let finds = head.brings(&base, &BTreeSet::from(["chain/src/Unused.sol"]));
    let finds = finds.ok_or("the lints did not look")?;
    assert!(
        finds.iter().any(|one| one.lint == "unused-code"),
        "{finds:?}"
    );
    let asked = Asked {
        clone: clone.folder.path(),
        base: base.commit().clone(),
        head: head.commit().clone(),
    };
    let switched = shelf.switched(&asked, &System::default())?;
    assert_eq!(switched.ok_or("a side was not read")?.len(), 1);
    Ok(())
}

/// Break: lose, where scripts are read before the contracts, which files the settings name for tests, and a change of a test
/// contract is told as not read.
#[test]
fn a_test_contract_beside_scripts_is_not_told_as_unread() -> Outcome {
    let clone = Clone::printing(TREES);
    let facts =
        r#"{"symbols": [], "files": [], "finds": [], "unread": [], "broken": []}"#;
    let place = Place::that_writes(facts)?;
    let settings = "[tests]\nfiles = [\"chain/checks/**\"]\n";
    write(clone.folder.path(), "callers.toml", settings);
    let holding = |late: &str| {
        clone.holding(&[
            ("package.json", "{}"),
            ("page.js", "export {}\n"),
            ("src/Unused.sol", include_str!("solidity/src/Unused.sol")),
            ("checks/Late.sol", late),
        ])
    };
    let asked = Asked {
        clone: clone.folder.path(),
        base: holding("contract Late {}\n"),
        head: holding("contract Later {}\n"),
    };
    let machine = System::default();
    let index = clone.read_with(place.path(), Whose::Ours, &machine, &asked.head)?;
    let gaps = index.reaches(&asked, None, &machine)?.gaps;
    assert!(!gaps.iter().any(|gap| gap.contains("Late.sol")), "{gaps:?}");
    Ok(())
}

/// Breaks: follow calls to any depth, or any number of values on their way through them; or count no call that stands in
/// another.
#[test]
fn contracts_whose_calls_have_no_end_are_not_read() {
    let clone = Clone::printing(TREES);
    for (file, why) in [
        (
            ("src/Deep.sol", include_str!("solidity/src/Deep.sol")),
            "a call of the contracts goes more than 100 functions deep",
        ),
        (
            ("src/Wide.sol", include_str!("solidity/wide.txt")),
            "the calls of the contracts pass on more than 2000000 values",
        ),
        (
            ("src/Nested.sol", include_str!("solidity/nested.txt")),
            "the calls of the contracts pass on more than 2000000 values",
        ),
    ] {
        let commit = clone.holding(&[file]);
        let index = clone.read(&commit).expect("the ways are read");
        let text = String::from_utf8(index.written().expect("it writes")).expect("text");
        assert!(
            text.contains(why),
            "{why}: {}",
            &text[text.len().saturating_sub(400)..]
        );
    }
}
