//! The switches at the guards of a contract, from the tree that solc printed of `guards/`.

use crate::{
    compiled::Written as _,
    contracts::Clone,
};
use co_callers::{
    Asked,
    NoIndex,
    Shelf,
    Switched,
    Why,
};
use co_core::System;
use co_fixtures::github::Repo as _;
use std::fs;

const VAULT: &str = include_str!("guards/Vault.sol");
const OWN: &str = include_str!("guards/lib/Own.sol");
const TREES: &str = include_str!("guards/trees.json");
const DEEP: &str = include_str!("guards/Deep.sol");
const DEEP_TREES: &str = include_str!("guards/deep.json");
/// Contracts of which two read the word of their block, and one has a guard.
const WORD: [(&str, &str); 3] = [
    ("src/Dice.sol", include_str!("guards/word/Dice.sol")),
    ("src/Drum.sol", include_str!("guards/word/Drum.sol")),
    ("src/Till.sol", include_str!("guards/word/Till.sol")),
];
const WORD_TREES: &str = include_str!("guards/word/trees.json");
/// The lint's name.
const LINT: &str = "untested-guard";

/// The project after a change from `before`.
fn switched(before: &[(&str, &str)]) -> Vec<Switched> {
    looked(before).expect("both sides were read")
}

/// The same; none where a side was not read.
fn looked(before: &[(&str, &str)]) -> Option<Vec<Switched>> {
    looked_from(TREES, before)
}

/// The same, where solc printed `trees` of the side before.
fn looked_from(trees: &str, before: &[(&str, &str)]) -> Option<Vec<Switched>> {
    let clone = Clone::printing(TREES);
    let beside = clone.folder.path().join("beside");
    fs::create_dir(&beside).expect("a folder");
    for (file, text) in [("foundry.toml", ""), ("Dice.sol", "block.prevrandao")] {
        fs::write(beside.join(file), text).expect("another project");
    }
    let settings = "[tests]\nfiles = [\"chain/checks/**\"]\n";
    fs::write(clone.folder.path().join("callers.toml"), settings).expect("settings");
    let kept = tempfile::tempdir().expect("a folder");
    let shelf = Shelf::of(kept.path(), &"acme/vaults".parse().expect("a repository"));
    let library = ("lib/Own.sol", OWN);
    let block = [
        ("Dice.sol", "block.prevrandao"),
        ("checks/Fork.sol", "vm.rollFork(5);"),
        ("more/lib/Roll.sol", "block.prevrandao"),
        ("test/Dice.t.sol", "vm.prevrandao(5);"),
        ("test/lib/Fork.sol", "vm.rollFork(5);"),
        ("test/Vault.t.sol", "vm.roll(5);"),
        ("lib/Vm.sol", "vm.prevrandao(5);"),
    ];
    let read = |trees: &str, files: &[(&str, &str)]| {
        clone.prints(trees);
        let commit = clone.holding(&[files, &[library], &block].concat());
        let index = clone.read(&commit).expect("an index");
        shelf.keep(&index, None).expect("kept");
        commit
    };
    let base = read(trees, before);
    let head = read(TREES, &[("src/Vault.sol", VAULT)]);
    let asked = Asked {
        clone: clone.folder.path(),
        base,
        head,
    };
    let switched = shelf.switched(&asked, &System::default());
    switched.expect("an answer")
}

/// Breaks: any rule of what a guard is. No guard: a modifier that writes, in a condition too, that ends after the function or that another
/// contract overrides; a refusal that has an `else` behind it, or no condition before it; a library's modifier whose
/// check names what the contract may not know; a check in a function that has to set the pointer it gives back; a call of a
/// function that may come back, or of which nothing says that it refuses.
#[test]
fn each_guard_is_named_with_its_line_and_what_else_refuses_is_not() {
    let projects = switched(&[]);
    let [project] = &projects[..] else {
        panic!("one project: {projects:?}")
    };
    let finds = project.finds(LINT, |_| true);
    let named: Vec<String> = finds
        .iter()
        .map(|found| format!("{} {}", found.line, found.key))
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
            "26 Vault.pay: require(token.transfer(msg.sender, amount))",
            "31 Vault.early: _late(until)",
            "33 Vault.close: early",
            "34 Vault.close: _late(by)",
            "38 Vault.close: _both(by)",
            "43 Vault._late: revert Late(by)",
            "57 Vault._either: revert Late(by)",
            "61 Vault._both: _late(by)",
            "61 Vault._both: _zero()",
            "72 half: revert()",
            "77 Door.shut: revert()",
            "82 Gate.shut: revert()",
            "87 Ways.often: revert()",
            "89 Ways.go: require(by < 9)",
            "89 Ways.go: require(by > 3)",
            "91 Ways.end: _ends(by)",
            "92 Ways._ends: _none()",
            "92 Ways._ends: _last(by)",
            "93 Ways._last: _none()",
        ]
    );
    assert_eq!(finds[0].file, "chain/src/Vault.sol");
    assert_eq!(
        finds[0].says,
        "with `revert Late(spare)` off in `Vault.open`, every test still passes"
    );
    assert_eq!(
        project.sets_block,
        [
            "chain/checks/Fork.sol",
            "chain/test/Dice.t.sol",
            "chain/test/lib/Fork.sol"
        ]
    );
    assert_eq!(
        project.reads_word,
        ["chain/Dice.sol", "chain/more/lib/Roll.sol"]
    );
    assert_eq!(project.words().len(), named.len());
    assert_eq!(project.finds(LINT, |index| index == 2)[0], finds[2]);
}

/// Breaks: put a switch before a condition, whose call would not happen; lay a library's file; or count the bytes of a
/// text as letters.
#[test]
fn a_switch_stands_right_before_what_refuses() {
    let files = &switched(&[])[0].files;
    assert_eq!(files.keys().collect::<Vec<_>>(), ["chain/src/Vault.sol"]);
    let text = &files["chain/src/Vault.sol"];
    for line in [
        "if (end == 0) if (_guardOn1(2)) revert Zero(); until = end;",
        "external onlyOwner_guardOff3 counted locked written {",
        " require((end > until) || !_guardOn1(4), unicode\"früher\");",
        " require((token.transfer(msg.sender, amount)) || !_guardOn1(8));",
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

/// Breaks: say that the contracts were not read where the change brings the first code of the repository.
#[test]
fn each_guard_of_the_first_code_gets_a_switch() {
    let clone = Clone::printing(TREES);
    let folder = clone.folder.path();
    folder.run(&["commit", "-q", "--allow-empty", "-m", "no code"]);
    let base = folder.head().parse().expect("a commit");
    let head = clone.holding(&[("src/Vault.sol", VAULT), ("lib/Own.sol", OWN)]);
    let kept = tempfile::tempdir().expect("a folder");
    let shelf = Shelf::of(kept.path(), &"acme/vaults".parse().expect("a repository"));
    let nothing = NoIndex::Never(Why::NoCode);
    shelf.keep_none(&base, None, nothing).expect("kept");
    let index = clone.read(&head).expect("an index");
    shelf.keep(&index, Some(&base)).expect("kept");
    let asked = Asked {
        clone: folder,
        base,
        head,
    };
    let looked = shelf.switched(&asked, &System::default());
    let projects = looked.expect("an answer").expect("both sides were read");
    let finds = |of: &[Switched]| of[0].finds(LINT, |_| true).len();
    assert_eq!(finds(&projects), finds(&switched(&[])));
}

/// Breaks: ask about a guard that stood before; or take a second one of the same words for it.
#[test]
fn a_guard_that_stood_before_gets_no_switch() {
    assert!(switched(&[("src/Vault.sol", VAULT)]).is_empty());
}

/// Breaks: compare a guard without its condition, or with the innermost alone, or a modifier by its name or without what it is given; ask
/// about one that is only laid out anew, or about the others of the same words.
#[test]
fn a_guard_whose_condition_changed_is_new() {
    let asked = |stood: &str, stands: &str| {
        // The tree tells places, so both sides are as long.
        assert_eq!(stood.len(), stands.len());
        assert_eq!(VAULT.matches(stands).count(), 1, "{stands}");
        let projects = switched(&[("src/Vault.sol", &VAULT.replace(stands, stood))]);
        let finds = projects.iter().flat_map(|one| one.finds(LINT, |_| true));
        finds.map(|found| found.key).collect::<Vec<_>>()
    };
    assert_eq!(
        asked("amount > 8", "amount > 9"),
        ["Vault.pay: revert Late(amount)"]
    );
    // The second stands in the `else` of the first.
    assert_eq!(
        asked("amount == 1", "amount == 0"),
        ["Vault.pay: revert Zero()", "Vault.pay: revert Late(amount)"]
    );
    assert_eq!(asked("by > 9", "by > 8"), ["Vault._late: revert Late(by)"]);
    assert_eq!(
        asked("by < until", "by > until"),
        ["Vault.close: _late(by)"]
    );
    assert_eq!(
        asked("spare < until", "spare > until"),
        ["Vault.open: revert Late(spare)", "Vault.pay: open"]
    );
    assert_eq!(asked("open(61)", "open(60)"), ["Vault.pay: open"]);
    assert_eq!(asked("(end ==0 )", "(end == 0)"), [""; 0]);
}

/// Breaks: compare a guard without the branch it stands in.
#[test]
fn a_guard_that_went_to_the_other_branch_is_new() {
    let place = |call: &str, within: &str| {
        let start =
            VAULT.find(within).expect("the calls") + within.find(call).expect("it");
        format!("\"{start}:{}:1\"", call.len())
    };
    let both = "{ _late(by); } else { _zero(); }";
    let (late, zero) = (place("_late(by)", both), place("_zero()", both));
    assert!(
        TREES.contains(&late) && TREES.contains(&zero),
        "{late} {zero}"
    );
    let parts: Vec<String> = TREES
        .split(&late)
        .map(|part| part.replace(&zero, &late))
        .collect();
    let edited = format!("{VAULT}\n");
    let projects = looked_from(&parts.join(&zero), &[("src/Vault.sol", &edited)]);
    let projects = projects.expect("both sides were read");
    let finds = projects.iter().flat_map(|one| one.finds(LINT, |_| true));
    let keys: Vec<String> = finds.map(|found| found.key).collect();
    assert_eq!(keys, ["Vault._both: _late(by)", "Vault._both: _zero()"]);
}

/// Breaks: ask each call anew whether it comes back, and forty functions of two calls each have no end; or follow the calls
/// by calls of our own, and a long chain takes the whole stack.
#[test]
fn a_long_chain_of_helpers_is_read() {
    let read = |trees: &str| {
        let clone = Clone::printing(trees);
        let commit = clone.holding(&[("src/Deep.sol", DEEP)]);
        let index = clone.read(&commit).expect("an index");
        // Whether the call that `start` makes below its `if` is a guard.
        format!("{index:?}").contains(r#""step1()""#)
    };
    assert!(!read(DEEP_TREES), "it comes back");

    // Copies of `step39`, whose ids are 395 to 404, each of which calls the next. The last one reverts.
    let at = |node: &str| DEEP_TREES.find(node).expect(node);
    let nodes = at(r#"{"body":{"id":403,"#)..at(r#",{"body":{"id":407,"#);
    let (count, node) = (20_000, &DEEP_TREES[nodes.clone()]);
    let copies = (0..count).map(|copy| {
        let ids = 1000 + 2 * copy;
        let copied = node
            .replace(r#""id":39"#, &format!(r#""id":{ids}"#))
            .replace(r#""id":40"#, &format!(r#""id":{}"#, ids + 1))
            .replace(":408,", &format!(":{}4,", ids + 3));
        match copy + 1 == count {
            true => copied
                .replace("step40", "revert")
                .replace("t_function_internal", "t_function_revert"),
            false => copied,
        }
    });
    let copies = copies.collect::<Vec<_>>().join(",");
    let trees = [
        &DEEP_TREES[..nodes.start],
        &copies,
        &DEEP_TREES[nodes.end..],
    ];
    let trees = trees.concat().replace(":404,", ":10014,");
    assert!(read(&trees), "each way through it ends in a refusal");
}

/// Breaks: keep the condition around each guard whatever its length, or the checks of its modifier, so that a small contract
/// fills the memory.
#[test]
fn guards_that_repeat_too_much_are_not_read() {
    // What stands at `place` takes a hundred thousand bytes, and the node between `from` and `to` stands two hundred times.
    let refused =
        |(file, text, trees): (&str, &str, &str), place: &str, from, to: &str| {
            let start = trees.find(from).expect(from);
            let length = trees[start..].find(to).expect(to) + to.len();
            let node = &trees[start..start + length];
            let (at, rest) = place.split_once(':').expect("a place");
            let (_, source) = rest.split_once(':').expect("a source");
            let trees = trees.replace(node, &vec![node; 200].join(",")).replace(
                &format!(r#""src":"{place}""#),
                &format!(r#""src":"{at}:100000:{source}""#),
            );
            let clone = Clone::printing(&trees);
            let long = format!("{text}{}", " ".repeat(100_000));
            let commit = clone.holding(&[(file, &long), ("lib/Own.sol", OWN)]);
            let index = clone.read(&commit).expect("who calls whom is known");
            let index = format!("{index:?}");
            let why = "the guards of the contracts repeat more than";
            assert!(index.contains(why), "{place}: {index}");
        };
    // A `require` below a long condition.
    refused(
        ("src/Deep.sol", DEEP, DEEP_TREES),
        "1986:6:0",
        r#"{"expression":{"arguments":[{"commonType":{"typeIdentifier":"t_uint256","typeString":"uint256"},"id":419,"#,
        r#""nodeType":"ExpressionStatement","src":"1996:15:0"}"#,
    );
    // The long modifier `open`, named again and again.
    refused(
        ("src/Vault.sol", VAULT, TREES),
        "288:100:1",
        r#"{"arguments":[{"hexValue":"3630","id":156,"#,
        r#""nodeType":"ModifierInvocation","src":"675:8:1"}"#,
    );
}

/// Break: take the guards of a file that the side before holds, and that was not read there, for new ones.
#[test]
fn a_guard_that_may_have_stood_unread_gets_no_switch() {
    let unread = format!("import \"./None.sol\";\n{VAULT}");
    // One that is read: without any there is no index.
    let read = ("src/Read.sol", "contract Read {}");
    assert!(looked(&[("src/Vault.sol", &unread), read]).is_none());
}

/// Breaks: say of a commit without a project that its contracts were not read, though its contract is a text of a test; or
/// say of one whose project has no index yet that it adds no guard.
#[test]
fn only_a_project_of_contracts_can_have_guards_unread() {
    let clone = Clone::new();
    let folder = clone.folder.path();
    let kept = tempfile::tempdir().expect("a folder");
    let shelf = Shelf::of(kept.path(), &"acme/vaults".parse().expect("a repository"));
    let added = |file: &str| {
        let base = folder.commit_all("before").parse().expect("a commit");
        folder.put(file, VAULT).expect("written");
        let asked = Asked {
            clone: folder,
            base,
            head: folder.commit_all("after").parse().expect("a commit"),
        };
        let switched = shelf.switched(&asked, &System::default());
        switched.expect("an answer").map(|all| all.len())
    };
    folder.put("README.md", "Vaults.\n").expect("written");
    assert_eq!(added("tests/texts/Vault.sol"), Some(0));
    folder.put("chain/foundry.toml", "").expect("written");
    assert_eq!(added("chain/src/Vault.sol"), None);
}

/// The project with switches after a change from `base` to `head`, where the compilers 0.8.33 and `other` print the trees of
/// [`WORD`].
fn of_the_word(other: &str, base: &[(&str, &str)], head: &[(&str, &str)]) -> Switched {
    let clone = Clone::printing(WORD_TREES);
    clone.answers(other, WORD_TREES, &[]);
    let kept = tempfile::tempdir().expect("a folder");
    let shelf = Shelf::of(kept.path(), &"acme/tills".parse().expect("a repository"));
    let [base, head] = [base, head].map(|files| {
        let commit = clone.alone(files);
        let index = clone.read(&commit).expect("an index");
        shelf.keep(&index, None).expect("kept");
        commit
    });
    let clone = clone.folder.path();
    let asked = Asked { clone, base, head };
    let switched = shelf.switched(&asked, &System::default());
    let switched = switched.expect("an answer").expect("both sides were read");
    let [project] = <[Switched; 1]>::try_from(switched).expect("one project");
    project
}

/// Breaks, each in turn: write the new name of the word for a compiler that knows the old one alone, or the old one for a
/// newer compiler; set the word of a chain before the merge, or of one that an old compiler brings, as that of a later one; or
/// take a comment or a field of that name for the word, or miss it in assembly.
#[test]
fn the_word_of_the_block_is_what_the_compiler_calls_it() {
    let random = (
        "--block-prevrandao",
        "0x0000000000000000000000000000000000000000000000006775617264000001",
    );
    let difficulty = ("--block-difficulty", "7454971902113611777");
    for (version, chain, name, (option, word)) in [
        ("0.8.15", "paris", "difficulty", difficulty),
        ("0.8.15", "london", "difficulty", difficulty),
        ("0.8.18", "london", "difficulty", difficulty),
        ("0.8.18", "paris", "prevrandao", random),
    ] {
        let settings = format!(
            "[profile.default]\nsolc = \"{version}\"\nevm_version = \"{chain}\"\n"
        );
        let settings = [("foundry.toml", settings.as_str())];
        let [base, head] =
            [&WORD[..2], &WORD[..]].map(|files| [&settings, files].concat());
        let project = of_the_word(version, &base, &head);
        let text = project.files.values().next().expect("a file");
        let reads = format!("return block.{name} != 0x");
        assert!(text.contains(&reads), "{version} {chain}: {text}");
        assert_eq!((project.option(), &*project.words()[0]), (option, word));
        let read = project.reads_word.iter();
        let read: Vec<_> = read.filter_map(|path| path.rsplit('/').next()).collect();
        assert_eq!(read, ["Dice.sol", "Drum.sol"], "{version} {chain}");
    }
}

/// Breaks, each in turn: count a guard once for each compiler that read it; call the word by the name that the newer one knows
/// alone; or take a compiler that forge picks by itself for one that the settings name.
#[test]
fn a_guard_that_two_compilers_read_goes_by_the_older() {
    let [(dice, _), (drum, _), till] = WORD;
    let of = |version: &str| {
        format!("pragma solidity ={version};\nimport {{Till}} from \"./Till.sol\";\n")
    };
    let (old, new) = (of("0.8.15"), of("0.8.33"));
    let settings = ("foundry.toml", "");
    let base = [settings, (dice, WORD[0].1), (drum, WORD[1].1)];
    for (one, other) in [(&old, &new), (&new, &old)] {
        let head = [settings, (dice, one), (drum, other), till];
        let project = of_the_word("0.8.15", &base, &head);
        assert_eq!(project.words().len(), 1);
        assert_eq!(project.option(), "--block-prevrandao");
        let text = project.files.values().next().expect("a file");
        assert!(text.contains("return block.difficulty != 0x"), "{text}");
    }
}
