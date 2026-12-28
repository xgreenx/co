//! What the lints of contracts say of small ones, each beside a twin that is right as it stands, from the tree that solc
//! printed of `solidity/`.

use crate::contracts::Clone;
use std::collections::BTreeSet;

const TREES: &str = include_str!("solidity/trees.json");
const NEAR: (&str, &str) = ("src/Near.sol", include_str!("solidity/src/Near.sol"));

/// What a change brings that adds the file `path` with `text`, by line: the lint and the names that it is about.
fn brought((path, text): (&str, &str)) -> Vec<String> {
    let clone = Clone::printing(TREES);
    let bare = ("src/Bare.sol", "");
    let read = |files: &[(&str, &str)]| {
        let commit = clone.holding(files);
        clone.read(&commit).expect("an index")
    };
    let (before, after) = (read(&[bare]), read(&[bare, (path, text)]));
    let touched = format!("chain/{path}");
    let finds = after.brings(&before, &BTreeSet::from([touched.as_str()]));
    let mut finds = finds.expect("the lints looked");
    finds.sort_by_key(|find| find.line);
    let lines: Vec<&str> = text.lines().collect();
    finds
        .iter()
        .map(|find| {
            let line = lines[find.line as usize - 1].trim();
            format!("{} {} | {line}", find.lint, find.key)
        })
        .collect()
}

/// Breaks: name two branches; or bits, bounds, several values, a call that answers anew each time, or a value that a branch
/// sets for the next one: no table says any of these.
#[test]
fn branches_on_one_value_are_named_where_a_table_could_say_them() {
    let finds = brought((
        "src/Branches.sol",
        include_str!("solidity/src/Branches.sol"),
    ));
    assert_eq!(
        finds,
        [
            "branches-on-one-value step:3 | if (step == Step.Open) {",
            "branches-on-one-value step:3 2 | if (step == Step.Open) return 19;",
        ]
    );
}

/// Breaks: name the ways of a token, which move the amount the other way round; or one copy without the other.
#[test]
fn a_body_that_stands_twice_is_named_at_both_places() {
    let finds = brought(("src/Copies.sol", include_str!("solidity/src/Copies.sol")));
    assert_eq!(
        finds,
        [
            "copied-block Vault::take | function take(uint256 amount) external {",
            "copied-block Vault::burn | function burn(uint256 value) external {",
        ]
    );
}

/// Break: leave out of a body the type of a cast, the bytes of a text, the side of a `++`, what assembly does, or which value
/// of several is taken.
#[test]
fn bodies_that_look_alike_and_do_something_else_are_no_copies() {
    assert_eq!(brought(NEAR), [""; 0]);
}

/// Breaks: name two numbers that are equal by chance, or a value that is worked out of another; or miss one hash under two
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

/// Break: name settings that nobody asks or sets together.
#[test]
fn flags_that_are_set_against_each_other_are_one_state() {
    let finds = brought(("src/Flags.sol", include_str!("solidity/src/Flags.sol")));
    assert_eq!(finds.len(), 1, "{finds:?}");
    assert!(
        finds[0].starts_with("flags-for-one-state ended paused started |"),
        "{finds:?}"
    );
}

/// Breaks: name a walk over a list that the owner alone makes longer, over one that its caller fills for itself, over one
/// that only the constructor sets, or in a call that costs no gas; or a loop over a list of each row.
#[test]
fn loops_that_others_make_longer_are_named_and_those_with_an_end_are_not() {
    let finds = brought(("src/Loops.sol", include_str!("solidity/src/Loops.sol")));
    let lints: Vec<&str> = finds
        .iter()
        .map(|find| find.split(' ').next().unwrap_or_default())
        .collect();
    assert_eq!(
        lints,
        ["open-list-loop", "loop-in-loop", "ask-in-loop"],
        "{finds:?}"
    );
}

/// Breaks: name what is reached by a sign, a `using`, a modifier, a base, an interface, as a value, or in assembly alone; or
/// what holds a place in storage; or miss an error, an event, a struct or a constant that nobody names.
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
