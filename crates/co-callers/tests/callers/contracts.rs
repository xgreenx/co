//! Contracts: who calls what, from the tree that solc printed of `contracts/`.

use crate::{
    Told as _,
    code::write,
};
use co_callers::{
    Asked,
    Changed,
    Contracts,
    Files,
    Index,
    Reaches,
    Reader as _,
};
use co_core::{
    Sha,
    System,
};
use co_fixtures::github::Repo as _;
use std::{
    fs,
    os::unix::fs::symlink,
};
use tempfile::TempDir;

/// What stands in for solc.
const SOLC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/callers/contracts/solc");
/// Where forge would keep it, below the home folder.
const KEPT: &str = ".svm/0.8.33";
const SETTINGS: &str = include_str!("contracts/foundry.toml");
/// The project, below its folder.
const FILES: [(&str, &str); 6] = [
    ("foundry.toml", SETTINGS),
    (
        "lib/kit/src/Kit.sol",
        include_str!("contracts/lib/kit/src/Kit.sol"),
    ),
    ("src/Diamond.sol", include_str!("contracts/src/Diamond.sol")),
    ("src/Roots.sol", include_str!("contracts/src/Roots.sol")),
    ("src/Shop.sol", include_str!("contracts/src/Shop.sol")),
    (
        "src/test/Shop.t.sol",
        include_str!("contracts/src/test/Shop.t.sol"),
    ),
];

/// A clone whose project lies below `chain/`, and the home folder of a compiler.
struct Clone {
    folder: TempDir,
    home: TempDir,
}

impl Clone {
    fn new() -> Clone {
        let folder = tempfile::tempdir().expect("a folder");
        folder.path().init("main");
        let home = tempfile::tempdir().expect("a home");
        let kept = home.path().join(KEPT);
        fs::create_dir_all(&kept).expect("a folder");
        symlink(SOLC, kept.join("solc-0.8.33")).expect("a link");
        Clone { folder, home }
    }

    /// The sha256 of what stands in for solc, as a reader tells it that does not know it.
    fn sum(&self, commit: &Sha) -> String {
        let why = self.index(commit, &[]).expect_err("an unknown compiler");
        assert!(why.contains("no sum of solc 0.8.33 is known"), "{why}");
        why.rsplit(' ').next().expect("the sum").to_owned()
    }

    /// The same of a commit of its own.
    fn known(&self) -> String {
        self.sum(&self.commit(&[]))
    }

    /// The index of `commit`, or why there is none, where the compiler may start.
    fn read(&self, commit: &Sha) -> Result<Index, String> {
        self.index(commit, &[self.sum(commit)])
    }

    /// What solc was asked last; nothing where it was not started.
    fn asked(&self) -> String {
        fs::read_to_string(self.home.path().join(KEPT).join("asked.json"))
            .unwrap_or_default()
    }

    /// A commit of the project, in which each `old` of a file is `new`.
    fn commit(&self, other: &[(&str, &str, &str)]) -> Sha {
        for (file, text) in FILES {
            let mut text = text.to_owned();
            for (_, old, new) in other.iter().filter(|(of, ..)| *of == file) {
                assert_eq!(text.matches(old).count(), 1, "{old:?} stands there once");
                text = text.replace(old, new);
            }
            write(self.folder.path(), &format!("chain/{file}"), &text);
        }
        let commit = self.folder.path().commit_all("the contracts");
        commit.parse().expect("a commit")
    }

    fn index(&self, commit: &Sha, sums: &[String]) -> Result<Index, String> {
        let contracts = Contracts {
            home: self.home.path(),
            sums,
        };
        let files = Files {
            clone: self.folder.path(),
            commit,
            runner: &System::default(),
        };
        let index = contracts.index(&files);
        index.map_err(|refusal| refusal.to_string())
    }

    /// What a change reaches that found each `old` where the project now has `new`: `(file, new, old)`.
    fn reaches(&self, change: &[(&str, &str, &str)]) -> Reaches {
        let base = self.commit(change);
        let head = self.commit(&[]);
        let index = self.read(&head).expect("an index");
        let asked = Asked {
            clone: self.folder.path(),
            base,
            head,
        };
        index
            .reaches(&asked, &System::default())
            .expect("git answers")
    }
}

/// Each name that a change of `file` changes, which put `new` in the place of `old`, with its ways.
fn ways(file: &str, new: &str, old: &str) -> Vec<(String, Vec<String>)> {
    let Reaches { changed, .. } = Clone::new().reaches(&[(file, new, old)]);
    let told = |one: Changed| {
        let ways = one.ways.iter().map(|way| way.told()).collect();
        (one.name, ways)
    };
    changed.into_iter().map(told).collect()
}

/// What `ways` gives where one name changes.
fn way(file: &str, new: &str, old: &str) -> (String, Vec<String>) {
    let [one] = <[_; 1]>::try_from(ways(file, new, old)).expect("one changed name");
    one
}

#[test]
fn a_function_leads_up_to_whoever_calls_it_from_outside() {
    let (name, ways) = way("src/Shop.sol", "fee += amount;", "fee += amount + 1;");
    assert_eq!(name, "Shop::_charge");
    assert_eq!(
        ways,
        [
            "Route Shop::pay: Shop::pay",
            "Route Shop::receive, untested: Shop::receive",
            "Route Raw::byCall, untested: Shop::pay < Raw::byCall"
        ]
    );
}

#[test]
fn a_constant_and_a_modifier_lead_up_to_who_uses_them() {
    let (name, ways) = way("src/Shop.sol", "GRACE = 3 days", "GRACE = 2 days");
    assert_eq!(name, "Shop::GRACE");
    assert_eq!(
        ways,
        [
            "Route Shop::late, untested: Shop::late",
            "Route Raw::byText, untested: Shop::late < Raw::byText?"
        ]
    );
    let (name, ways) = way(
        "src/Shop.sol",
        "require(msg.sender == OWNER);",
        "require(tx.origin == OWNER);",
    );
    assert_eq!(name, "Shop::onlyOwner");
    // What a library calls back is reached from the library's own door.
    assert_eq!(
        ways,
        [
            "Route Shop::set(uint256), untested: Shop::set(uint256)",
            "Route Shop::set(uint256,uint256), untested: Shop::set(uint256,uint256)",
            "Route Shop::upgrade, untested: Shop::_allow < Shop::upgrade?",
        ]
    );
}

#[test]
fn what_a_library_calls_back_is_reached_through_it() {
    let (name, ways) = way(
        "src/Shop.sol",
        "require(amount > 0);",
        "require(amount > 1);",
    );
    assert_eq!(name, "Shop::_before");
    assert_eq!(
        ways,
        [
            "Route Shop::pay: Shop::pay?",
            "Route Raw::byCall, untested: Shop::pay? < Raw::byCall"
        ]
    );
}

#[test]
fn a_function_of_a_library_is_its_own_door_where_others_may_call_it() {
    let (name, ways) = way("src/Shop.sol", "return one * 2;", "return one + one;");
    assert_eq!(name, "Sums::twice");
    assert_eq!(
        ways,
        [
            "Route Sums::shown, untested: Sums::shown",
            "Route Shop::pay: Shop::pay",
            "Route Raw::byCall, untested: Shop::pay < Raw::byCall",
        ]
    );
}

/// Breaks: follow `super` to the function that solc names, not to the next one in the line of the deployed contract.
#[test]
fn super_goes_along_the_line_of_the_deployed_contract() {
    let (name, ways) = way("src/Diamond.sol", "steps += 2;", "steps += 4;");
    assert_eq!(name, "Left::count");
    assert_eq!(
        ways,
        ["Route Base::tick, untested: Right::count? < Both::count? < Base::tick?"]
    );
}

#[test]
fn an_answer_in_a_contract_that_the_caller_does_not_know_is_found() {
    let (name, ways) = way("src/Diamond.sol", "return block.number;", "return 3;");
    assert_eq!(name, "Answers::name");
    assert_eq!(ways, ["Route Asks::ask, untested: Asks::ask?"]);
}

#[test]
fn an_abstract_contract_that_nobody_deploys_has_doors_too() {
    let (name, ways) = way("src/Diamond.sol", "return 7;", "return 8;");
    assert_eq!(name, "Alone::inner");
    assert_eq!(ways, ["Route Alone::lonely, untested: Alone::lonely"]);
}

/// Break: join an interface with the contracts that name it alone.
#[test]
fn a_call_through_an_interface_may_mean_each_contract_that_answers_it() {
    let (name, ways) = way("src/Roots.sol", "return made();", "return made() + 1;");
    assert_eq!(name, "MadeRoots::root");
    assert_eq!(
        ways,
        [
            "Route MadeRoots::root, untested: ",
            "Route Verifier::verify, untested: Verifier::verify?",
            "Route Raw::bySelector, untested: Raw::bySelector?",
        ]
    );
    let (name, _) = way(
        "src/Roots.sol",
        "uint256 public root;",
        "uint256 public  root;",
    );
    assert_eq!(name, "KeptRoots::root");
}

#[test]
fn a_function_is_found_by_its_signature_and_by_a_call_that_is_only_packed() {
    let (_, ways) = way("src/Shop.sol", "since + GRACE <", "since + GRACE <=");
    assert_eq!(
        ways,
        [
            "Route Shop::late, untested: ",
            "Route Raw::byText, untested: Raw::byText?",
        ]
    );
    let (_, ways) = way(
        "src/Shop.sol",
        "_charge(amount.twice());",
        "_charge(amount);",
    );
    assert_eq!(
        ways,
        [
            "Route Shop::pay: ",
            "Route Raw::byCall, untested: Raw::byCall",
        ]
    );
}

#[test]
fn a_constructor_runs_at_a_deployment() {
    let (name, ways) = way("src/Shop.sol", "fee = first;", "fee = first + 1;");
    assert_eq!(name, "Shop::constructor");
    assert_eq!(
        ways,
        [
            "Deployment Shop::constructor: ",
            "Route Raw::build, untested: Raw::build",
            "Route Raw::code, untested: Raw::code",
        ]
    );
}

#[test]
fn what_no_door_reaches_has_no_way() {
    assert_eq!(
        way("src/Roots.sol", "    return 1;\n}", "    return 2;\n}"),
        ("unused".to_owned(), Vec::new())
    );
}

/// Breaks: leave out what stands in no function; or the calls whose target nobody can tell.
#[test]
fn what_is_not_traced_is_said() {
    let clone = Clone::new();
    let reaches = clone.reaches(&[
        ("src/Shop.sol", "address buyer;", "address payable buyer;"),
        ("foundry.toml", "cancun", "osaka"),
    ]);
    assert_eq!(reaches.changed, []);
    assert_eq!(
        reaches.gaps,
        [
            "3 calls go to an address chosen as the contract runs, such as in `Raw::bySelector` at chain/src/Roots.sol:35: what stands there is not known.",
            "What uses these is not traced, since they stand in no function: `struct Order` in chain/src/Shop.sol.",
            "What the contracts are compiled with changes, which is not traced: `chain/foundry.toml`.",
        ]
    );
}

#[test]
fn a_test_and_a_comment_change_nothing() {
    for change in [
        ("src/Shop.sol", "/// Pays.", "/// Pays it."),
        ("src/test/Shop.t.sol", "shop.pay(2);", "shop.pay(3);"),
    ] {
        let reaches = Clone::new().reaches(&[change]);
        assert_eq!(reaches.changed, []);
    }
}

/// Breaks: ask solc for the tests; or leave out a library; or let solc read a path by itself.
#[test]
fn solc_gets_the_text_of_the_contracts_and_of_what_they_import() {
    let clone = Clone::new();
    let head = clone.commit(&[]);
    clone.read(&head).expect("an index");
    let asked = clone.asked();
    for (file, _) in FILES.iter().filter(|(file, _)| file.ends_with(".sol")) {
        let named = asked.contains(&format!("\"{file}\":{{\"content\""));
        assert_eq!(named, !file.contains("test"), "{file}");
    }
    assert!(asked.contains(r#""evmVersion":"cancun""#), "{asked}");
}

/// Breaks: start a program that the settings name; or a file that is no official build; or follow a path or a link out of
/// the repository.
#[test]
fn what_leads_out_of_the_repository_is_refused() {
    let clone = Clone::new();
    let sums = [clone.known()];
    assert_eq!(
        clone.asked(),
        "",
        "a compiler that nobody knows does not start"
    );
    let refused = |settings: (&str, &str)| {
        let head = clone.commit(&[("foundry.toml", settings.0, settings.1)]);
        clone.index(&head, &sums).expect_err("no index")
    };
    let why = refused(("\"0.8.33\"", "\"./solc\""));
    assert!(why.contains("no version of solc"), "{why}");
    let why = refused(("src = \"src\"", "src = \"../../src\""));
    assert!(why.contains("out of their repository"), "{why}");
    let beside = tempfile::tempdir().expect("a folder");
    write(beside.path(), "Key.sol", "a key");
    symlink(beside.path(), clone.folder.path().join("chain/lib/out")).expect("a link");
    let import = ("src/Roots.sol", "\"./Shop.sol\"", "\"out/Key.sol\"");
    let head = clone.commit(&[import]);
    // git holds the link as a file of one line, so the library is looked for on the disk.
    let why = clone.index(&head, &sums).expect_err("no index");
    assert!(why.contains("out of their repository"), "{why}");
    assert_eq!(clone.asked(), "");
}

/// Break: take the newest compiler, whatever the contracts allow.
#[test]
fn without_a_version_in_the_settings_the_contracts_name_it() {
    let clone = Clone::new();
    let unpinned = ("foundry.toml", "solc = \"0.8.33\"\n", "");
    let old = (
        "src/Roots.sol",
        "pragma solidity ^0.8.20;",
        "pragma solidity >=0.8.0 <0.8.34;",
    );
    let head = clone.commit(&[unpinned, old]);
    let sums = [clone.sum(&head)];
    clone
        .index(&head, &sums)
        .expect("0.8.33 is the newest that fits");
    let newer = (
        "src/Roots.sol",
        "pragma solidity ^0.8.20;",
        "pragma solidity ^0.9.1;",
    );
    let head = clone.commit(&[unpinned, newer]);
    let why = clone.index(&head, &sums).expect_err("no index");
    assert!(why.contains("no version of solc"), "{why}");
    fs::remove_dir_all(clone.home.path().join(".svm")).expect("removed");
    let head = clone.commit(&[unpinned, old]);
    let why = clone.index(&head, &[]).expect_err("no index");
    assert!(why.contains("solc 0.8.33 is not at"), "{why}");
}

/// Breaks: let one project that does not read take the others along; or take a project among the tests for one.
#[test]
fn a_project_that_does_not_read_leaves_the_others() {
    let clone = Clone::new();
    let folder = clone.folder.path();
    write(
        folder,
        "zoo/foundry.toml",
        "[profile.default]\nsrc = \"/etc\"\n",
    );
    write(folder, "tests/zoo/foundry.toml", "no settings");
    let head = clone.commit(&[]);
    let sums = [Clone::new().known()];
    let index = clone.index(&head, &sums).expect("an index");
    let text = String::from_utf8(index.written().expect("it writes")).expect("text");
    assert!(text.contains("Shop::pay"), "{text}");
    let said = "Of one project: the contracts lead out of their repository, so they are not read.";
    assert!(
        text.contains(said) && !text.contains("foundry.toml does not read"),
        "{text}"
    );
}

/// Break: start solc with the environment of its caller.
#[test]
fn solc_gets_nothing_of_its_caller_s_environment() {
    let clone = Clone::new();
    clone.read(&clone.commit(&[])).expect("an index");
    let had = clone.home.path().join(KEPT).join("had.txt");
    let had = fs::read_to_string(had).expect("its environment");
    // What a shell sets by itself.
    let own = ["PWD=", "OLDPWD=", "SHLVL=", "_=", "PATH="];
    let given = had
        .lines()
        .filter(|line| !own.iter().any(|one| line.starts_with(one)));
    assert_eq!(given.collect::<Vec<_>>(), [""; 0]);
}
