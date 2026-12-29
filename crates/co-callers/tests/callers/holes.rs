//! The holes of contracts, from the tree that solc printed of `holes/`.

use crate::contracts::Clone;
use co_callers::Find;
use std::collections::BTreeSet;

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
    let finds = after.brings(&before, &BTreeSet::from(["chain/src/Holes.sol"]));
    let mut finds = finds.expect("the lints looked");
    finds.retain(|find| find.lint == "contract-hole");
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

/// Break: compare nothing with the side before.
#[test]
fn what_stood_before_the_change_is_no_find() {
    let holes = [("src/Holes.sol", HOLES)];
    assert_eq!(brought(&holes, &holes), []);
}
