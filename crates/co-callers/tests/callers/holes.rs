//! The holes of contracts and the checks that a setter loosens, from the tree that solc printed of `holes/`.

use crate::contracts::Clone;
use co_callers::Find;
use std::collections::BTreeSet;

const CHECKS: &str = include_str!("holes/Checks.sol");
const HOLES: &str = include_str!("holes/Holes.sol");
const TREES: &str = include_str!("holes/trees.json");

/// What a change from `before` to `after` brings, each a list of files with their texts.
fn brought(before: &[(&str, &str)], after: &[(&str, &str)]) -> Vec<Find> {
    let clone = Clone::printing(TREES);
    let bare = ("src/Bare.sol", "");
    let read = |files: &[(&str, &str)]| {
        let commit = clone.holding(&[files, &[bare]].concat());
        clone.read(&commit).expect("an index")
    };
    let (before, after) = (read(before), read(after));
    let touched = ["chain/src/Checks.sol", "chain/src/Holes.sol"];
    let finds = after.brings(&before, &BTreeSet::from(touched));
    let mut finds = finds.expect("the lints looked");
    finds.retain(|find| ["contract-hole", "loosened-check"].contains(&&*find.lint));
    finds.sort_by_key(|find| find.line);
    finds
}

/// Break: any rule of a hole; or run no function that an entry calls; or take a call of a member for one of the caller.
#[test]
fn each_classic_hole_is_named_and_its_safe_twin_is_not() {
    let finds = brought(&[], &[("src/Holes.sol", HOLES)]);
    let keys: Vec<&str> = finds.iter().map(|find| find.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "Open.call: Call",
            "Open.callForData: Call",
            "Open.transfer: Transfer",
            "Open.end: End",
            "Open.signer: Signer",
            "Open.pull: Pull",
            "Open.chance: Chance",
            "Open.packed: Packed",
            "Open._run: Delegate",
            "Open._add: Value",
        ]
    );
}

/// Breaks: leave out the setter's own checks; or what the callers of the two must be; or that the stored value and the
/// check share an input.
#[test]
fn a_setter_that_changes_what_a_check_read_is_named_with_both_places() {
    let finds = brought(&[], &[("src/Checks.sol", CHECKS)]);
    let says: Vec<_> = finds.iter().map(|find| (find.line, &*find.says)).collect();
    assert_eq!(
        says,
        [
            (
                15,
                "`setFee` changes `fee`, which `allowDiscount` checks at chain/src/Checks.sol:22 before it stores \
                 `discounts`"
            ),
            (
                16,
                "`setShare` changes `share`, which `allowDiscount` checks at chain/src/Checks.sol:23 before it stores \
                 `discounts`"
            ),
        ]
    );
}

/// Break: compare nothing with the side before.
#[test]
fn what_stood_before_the_change_is_no_find() {
    let before = [("src/Holes.sol", HOLES)];
    let after = [("src/Holes.sol", HOLES), ("src/Checks.sol", CHECKS)];
    let finds = brought(&before, &after);
    let files: Vec<&str> = finds.iter().map(|find| find.file.as_str()).collect();
    assert_eq!(files, ["chain/src/Checks.sol"; 2]);
}
