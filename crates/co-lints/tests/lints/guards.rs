//! The switches at the guards of a contract, from the tree that solc printed of `guards/`.

use std::{
    fs,
    io::Write,
    path::Path,
};

use co_lints::Switched;
use tempfile::NamedTempFile;

use crate::solidity::{
    FORGE,
    Printed,
};

const VAULT: &str = include_str!("guards/Vault.sol");
const OWN: &str = include_str!("guards/lib/Own.sol");
const TREES: &str = include_str!("guards/trees.json");

/// The project after a change from `before`, whose library lies on the disk as it does in a clone. The tests share the
/// folder, so the file comes to its place whole: another test never reads it half written.
fn switched(before: &[(&str, &str)]) -> Vec<Switched> {
    let library = Path::new(env!("CARGO_TARGET_TMPDIR")).join("chain/lib");
    fs::create_dir_all(&library).expect("a folder");
    let mut file = NamedTempFile::new_in(&library).expect("a file");
    file.write_all(OWN.as_bytes()).expect("its text");
    file.persist(library.join("Own.sol")).expect("its place");
    let after = Printed::texts(&[("src/Vault.sol", VAULT)]);
    let read = Printed(FORGE, TREES)
        .contracts()
        .read(&Printed::texts(before), &after);
    assert_eq!(read.linted.unread, [""; 0]);
    read.switched
}

/// Breaks: any rule of what a guard is. No guard: a modifier that writes or that ends after the function; a check whose
/// condition moves tokens; a refusal that has an `else` behind it, or no condition before it; a library's modifier whose
/// check names what the contract may not know; a check in a function that has to set the pointer it gives back.
#[test]
fn each_guard_is_named_with_its_line_and_what_else_refuses_is_not() {
    let projects = switched(&[]);
    let [project] = &projects[..] else {
        panic!("one project: {projects:?}")
    };
    let finds = project.finds(|_| true);
    let named: Vec<String> = finds
        .iter()
        .map(|found| format!("{} {}", found.find.line, found.find.key))
        .collect();
    assert_eq!(
        named,
        [
            "13 Vault.open: revert Late(spare)",
            "15 Vault.constructor: revert Zero()",
            "17 Vault.extend: onlyOwner",
            "18 Vault.extend: require(end > until, unicode\"früher\")",
            "22 Vault.pay: open",
            "24 Vault.pay: revert Zero()",
            "25 Vault.pay: revert Late(amount)",
            "39 half: revert()",
        ]
    );
    assert_eq!(finds[0].file, "chain/src/Vault.sol");
    assert_eq!(project.words().len(), named.len());
    assert_eq!(project.finds(|index| index == 2)[0], finds[2]);
}

/// Breaks: put a switch before the condition, whose call would not happen; lay a library's file; or count the bytes of a
/// text as letters.
#[test]
fn a_switch_stands_right_before_what_refuses() {
    let files = &switched(&[])[0].files;
    assert_eq!(files.keys().collect::<Vec<_>>(), ["chain/src/Vault.sol"]);
    let text = &files["chain/src/Vault.sol"];
    for line in [
        "if (end == 0) if (_guardOn1(2)) revert Zero(); until = end;",
        "external onlyOwner_guardOff3 counted locked written {",
        "if (_guardOn1(4)) require(end > until, unicode\"früher\");",
        "external open_guardOff5(60) returns",
        "            if (_guardOn1(6)) revert Zero();",
        "} else if (amount > 9) if (_guardOn1(7)) revert Late(amount);",
        "if (amount == 7) revert Zero(); else until++;",
        "modifier onlyOwner_guardOff3() { if (_guardOn1(3)) { \n        _onlyOwner();\n         } _; }",
        "modifier open_guardOff5(uint256 spare) { if (_guardOn1(5)) {  if (block.timestamp + spare > until) revert \
         Late(spare);  } _; }",
        "return block.prevrandao != 0x6775617264000000 + switched;",
    ] {
        assert!(text.contains(line), "{line}\n{text}");
    }
}

/// Breaks: ask about a guard that stood before; or take a second one of the same words for it.
#[test]
fn a_guard_that_stood_before_gets_no_switch() {
    assert!(switched(&[("src/Vault.sol", VAULT)]).is_empty());
}
