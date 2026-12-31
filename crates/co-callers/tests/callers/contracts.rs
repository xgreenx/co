//! Contracts: who calls what, from the tree that solc printed of `contracts/`.

use crate::{
    NOWHERE,
    Told as _,
    code::write,
};
use co_callers::{
    Asked,
    Build,
    Changed,
    Compiler,
    Index,
    NoPart,
    Opened,
    Reaches,
    Readers,
    USUAL,
    Whose,
};
use co_core::{
    Command,
    CommandRunner,
    Done,
    RunError,
    Sha,
    System,
};
use co_fixtures::github::Repo as _;
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Mutex,
        atomic::{
            AtomicUsize,
            Ordering,
        },
    },
};
use tempfile::TempDir;

/// The folder with what stands in for solc and what that prints.
pub(crate) const FIXTURES: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/tests/callers/contracts");
/// Where forge would keep it, below the home folder.
pub(crate) const KEPT: &str = ".svm/0.8.33";
/// The address of the library as a repository of its own.
const KIT: &str = "https://github.com/ada/kit";
const SETTINGS: &str = include_str!("contracts/foundry.toml");
/// The project, below its folder.
const FILES: [(&str, &str); 7] = [
    ("foundry.toml", SETTINGS),
    (
        "lib/kit/src/Kit.sol",
        include_str!("contracts/lib/kit/src/Kit.sol"),
    ),
    ("src/Diamond.sol", include_str!("contracts/src/Diamond.sol")),
    ("src/Lines.sol", include_str!("contracts/src/Lines.sol")),
    ("src/Roots.sol", include_str!("contracts/src/Roots.sol")),
    ("src/Shop.sol", include_str!("contracts/src/Shop.sol")),
    (
        "src/test/Shop.t.sol",
        include_str!("contracts/src/test/Shop.t.sol"),
    ),
];

/// This machine with GitHub in a folder of its own.
#[derive(Default)]
pub(crate) struct Machine {
    /// The repositories by their addresses.
    serves: Vec<(&'static str, PathBuf)>,
    /// What git says where none has the address; as of one that needs a sign-in without it.
    says: Option<&'static str>,
    /// The addresses that were fetched from.
    fetched: Mutex<Vec<String>>,
    /// How many times git started to give files of a commit.
    gave: AtomicUsize,
}

impl Machine {
    /// One that finds `folder` at `address`.
    pub(crate) fn serving(address: &'static str, folder: &Path) -> Machine {
        Machine {
            serves: vec![(address, folder.to_owned())],
            ..Machine::default()
        }
    }

    /// One whose git finds nothing and `says` why.
    pub(crate) fn saying(says: &'static str) -> Machine {
        Machine {
            says: Some(says),
            ..Machine::default()
        }
    }
}

impl CommandRunner for Machine {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let mut words = command.argv().to_vec();
        if words.iter().any(|word| word == "cat-file") {
            self.gave.fetch_add(1, Ordering::Relaxed);
        }
        if let Some(at) = words.iter().position(|word| word == "--")
            && words.contains(&"fetch".to_owned())
        {
            let address = words[at + 1].clone();
            self.fetched.lock().expect("them").push(address.clone());
            let Some((_, folder)) = self.serves.iter().find(|(one, _)| *one == address)
            else {
                let says = self.says.unwrap_or(
                    "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
                );
                let end = ["sh", "-c", "echo \"$0\" >&2; exit 128", says];
                let end = command.clone().with_argv(end.map(str::to_owned));
                return System::default().run(&end);
            };
            // Git may go by https alone, so a folder is no address for it.
            words[at + 1] = folder.display().to_string();
            let words = ["env".to_owned(), "GIT_ALLOW_PROTOCOL=file".to_owned()]
                .into_iter()
                .chain(words);
            return System::default().run(&command.clone().with_argv(words));
        }
        System::default().run(command)
    }
}

/// A repository that names others as its submodules.
pub(crate) trait Linked {
    /// Commits all with each of `modules`: its path here, its address and its commit.
    fn commit_with(&self, modules: &[(String, &str, &str)]) -> Sha;
}

impl Linked for Path {
    fn commit_with(&self, modules: &[(String, &str, &str)]) -> Sha {
        let named = modules.iter().map(|(path, address, _)| {
            format!("[submodule \"{path}\"]\n\tpath = {path}\n\turl = {address}\n")
        });
        write(self, ".gitmodules", &named.collect::<String>());
        self.run(&["config", "uploadpack.allowAnySHA1InWant", "true"]);
        self.run(&["add", "."]);
        for (path, _, commit) in modules {
            let link = format!("160000,{commit},{path}");
            self.run(&["update-index", "--add", "--cacheinfo", &link]);
        }
        self.run(&["commit", "-q", "-m", "with submodules"]);
        self.head().parse().expect("a commit")
    }
}

/// A clone whose project lies below `chain/`, the home folder of a compiler, and the folder of its builds.
pub(crate) struct Clone {
    pub(crate) folder: TempDir,
    pub(crate) home: TempDir,
    pub(crate) kept: TempDir,
}

impl Clone {
    pub(crate) fn new() -> Clone {
        let folder = tempfile::tempdir().expect("a folder");
        folder.path().init("main");
        let home = tempfile::tempdir().expect("a home");
        let clone = Clone {
            folder,
            home,
            kept: tempfile::tempdir().expect("a folder"),
        };
        clone.install("0.8.33");
        clone
    }

    /// One whose compiler prints `trees` of whatever it is asked.
    pub(crate) fn printing(trees: &str) -> Clone {
        let clone = Clone::new();
        clone.prints(trees);
        clone
    }

    /// From now on its compiler prints `trees`.
    pub(crate) fn prints(&self, trees: &str) {
        write(self.home.path(), &format!("{KEPT}/trees.json"), trees);
    }

    /// A commit of a project that holds `files`, by their paths in it, and no other.
    pub(crate) fn holding(&self, files: &[(&str, &str)]) -> Sha {
        let chain = self.folder.path().join("chain");
        if chain.exists() {
            fs::remove_dir_all(&chain).expect("it goes");
        }
        for (path, text) in files.iter().chain(&[("foundry.toml", "")]) {
            write(&chain, path, text);
        }
        let folder = self.folder.path();
        folder.run(&["add", "-A"]);
        folder.run(&["commit", "-q", "--allow-empty", "-m", "the contracts"]);
        folder.head().parse().expect("a commit")
    }

    /// Puts what stands in for solc where forge would.
    fn install(&self, version: &str) {
        let kept = self.home.path().join(".svm").join(version);
        fs::create_dir_all(&kept).expect("a folder");
        let fixtures = Path::new(FIXTURES);
        for (from, to) in [
            ("solc", format!("solc-{version}")),
            ("trees.json", "trees.json".to_owned()),
        ] {
            fs::copy(fixtures.join(from), kept.join(to)).expect("copied");
        }
    }

    /// The index of `commit`, or why there is none.
    pub(crate) fn read(&self, commit: &Sha) -> Result<Index, NoPart> {
        self.read_on(&Machine::default(), commit)
    }

    fn read_on(
        &self,
        machine: &dyn CommandRunner,
        commit: &Sha,
    ) -> Result<Index, NoPart> {
        self.read_as(Whose::Ours, machine, commit)
    }

    pub(crate) fn read_as(
        &self,
        whose: Whose,
        machine: &dyn CommandRunner,
        commit: &Sha,
    ) -> Result<Index, NoPart> {
        self.read_with(Path::new(NOWHERE), whose, machine, commit)
    }

    /// The index of `commit`, whose scripts the programs in `typescript` read.
    pub(crate) fn read_with(
        &self,
        typescript: &Path,
        whose: Whose,
        machine: &dyn CommandRunner,
        commit: &Sha,
    ) -> Result<Index, NoPart> {
        let nowhere = Path::new(NOWHERE);
        let build = Build {
            clone: self.folder.path(),
            folder: self.kept.path(),
            program: nowhere,
            clippy: nowhere,
            compiler: Compiler::SERVES,
            toolchain: None,
            read_by: &USUAL,
            typescript,
            whose,
            opened: Opened::default(),
        };
        Readers::of(build, self.home.path()).index(commit, machine)
    }

    /// The text of the index of `commit`.
    fn text(&self, machine: &Machine, commit: &Sha) -> String {
        let index = self.read_on(machine, commit).expect("an index");
        String::from_utf8(index.written().expect("it writes")).expect("text")
    }

    /// How many times git gives files for the index of the project with `more` beside it.
    fn gives(&self, more: impl IntoIterator<Item = (String, &'static str)>) -> usize {
        for (path, text) in more {
            write(self.folder.path(), &path, text);
        }
        let machine = Machine::default();
        self.text(&machine, &self.commit(&[]));
        machine.gave.into_inner()
    }

    /// What solc was last asked to compile; nothing where it was not started.
    pub(crate) fn asked(&self) -> String {
        fs::read_to_string(self.kept.path().join("empty/asked.json")).unwrap_or_default()
    }

    /// A commit of the project, in which each `old` of a file is `new`.
    pub(crate) fn commit(&self, other: &[(&str, &str, &str)]) -> Sha {
        self.lay(other, |_| true);
        self.folder
            .path()
            .commit_all("the contracts")
            .parse()
            .expect("a commit")
    }

    pub(crate) fn lay(&self, other: &[(&str, &str, &str)], stays: impl Fn(&str) -> bool) {
        for (file, text) in FILES.iter().filter(|(file, _)| stays(file)) {
            let mut text = (*text).to_owned();
            for (_, old, new) in other.iter().filter(|(of, ..)| of == file) {
                assert_eq!(text.matches(old).count(), 1, "{old:?} stands there once");
                text = text.replace(old, new);
            }
            write(self.folder.path(), &format!("chain/{file}"), &text);
        }
    }

    /// A commit whose library is a submodule from `address`, and the repository of that library.
    fn commit_apart(&self, address: &str) -> (Sha, TempDir) {
        let kit = tempfile::tempdir().expect("a folder");
        kit.path().init("main");
        kit.path()
            .run(&["config", "uploadpack.allowAnySHA1InWant", "true"]);
        let (_, text) = FILES[1];
        write(kit.path(), "src/Kit.sol", text);
        let library = kit.path().commit_all("the library");
        self.lay(&[], |file| !file.starts_with("lib/"));
        let module = ("chain/lib/kit".to_owned(), address, library.as_str());
        (self.folder.path().commit_with(&[module]), kit)
    }

    /// What a change reaches that found each `old` where the project now has `new`: `(file, new, old)`.
    fn reaches(&self, change: &[(&str, &str, &str)]) -> Reaches {
        let base = self.commit(change);
        self.reaches_from(base, self.commit(&[]))
    }

    /// What the change from `base` to `head` reaches.
    pub(crate) fn reaches_from(&self, base: Sha, head: Sha) -> Reaches {
        let index = self.read(&head).expect("an index");
        let asked = Asked {
            clone: self.folder.path(),
            base,
            head,
        };
        index
            .reaches(&asked, None, &System::default())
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

/// Breaks: look at one deployed contract alone for what a library calls back; or for `super`.
#[test]
fn each_deployed_contract_answers_in_its_own_way() {
    for (new, old, name, by) in [
        ("amount > 2", "amount > 4", "Day::_before", "Till::close?"),
        ("amount > 3", "amount > 4", "Night::_before", "Till::close?"),
        (
            "steps += 5;",
            "steps += 4;",
            "Low::count",
            "Right::count? <",
        ),
    ] {
        let (changed, ways) = way("src/Lines.sol", new, old);
        assert_eq!(changed, name);
        assert!(ways.iter().any(|way| way.contains(by)), "{name}: {ways:?}");
    }
}

/// Break: take a function without a body for one that answers a call.
#[test]
fn a_function_without_a_body_answers_no_call() {
    let (name, ways) = way("src/Lines.sol", "external view virtual", "external virtual");
    assert_eq!((name.as_str(), ways), ("Bare::root", Vec::new()));
}

/// Break: keep each call of a line by itself.
#[test]
fn two_calls_on_one_line_are_kept_once() {
    let clone = Clone::new();
    let text = clone.text(&Machine::default(), &clone.commit(&[]));
    let (_, item) = text.split_once("Pair::_add\"").expect("the function");
    let (item, _) = item.split_once("\"name\"").unwrap_or((item, ""));
    assert_eq!(item.matches("\"by\"").count(), 1, "{item}");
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

/// Breaks: leave types out of the index; take one for a door; or take who names a changed one for unsure.
#[test]
fn a_type_leads_up_to_who_names_it() {
    let (name, ways) = way("src/Shop.sol", "address buyer;", "address payable buyer;");
    assert_eq!(name, "Shop::Order");
    assert_eq!(ways, ["Route Shop::place, untested: Shop::place"]);
}

/// Break: say nothing where a line only goes.
#[test]
fn a_line_that_goes_and_stood_in_no_item_is_said() {
    let using = "    using Sums for uint256;\n";
    let more = format!("{using}    using Sums for uint128;\n");
    let reaches = Clone::new().reaches(&[("src/Shop.sol", using, &more)]);
    assert_eq!(reaches.changed, []);
    let said = "The change is in contracts where no function, variable or type stands, at chain/src/Shop.sol:";
    assert!(
        reaches.gaps.iter().any(|gap| gap.starts_with(said)),
        "{:?}",
        reaches.gaps
    );
}

/// Breaks: leave out what stands in no item; or the calls whose target nobody can tell.
#[test]
fn what_is_not_traced_is_said() {
    let clone = Clone::new();
    let reaches = clone.reaches(&[
        (
            "src/Shop.sol",
            "using Sums for uint256;",
            "using Sums for uint128;",
        ),
        ("foundry.toml", "cancun", "osaka"),
    ]);
    assert_eq!(reaches.changed, []);
    assert_eq!(
        reaches.gaps,
        [
            "3 calls go to an address chosen as the contract runs, such as in `Raw::bySelector` at chain/src/Roots.sol:35: what stands there is not known.",
            "The change is in contracts where no function, variable or type stands, at chain/src/Shop.sol:18: whom it meets is not known.",
            "What the contracts are compiled with changes, whom that meets is not known: `chain/foundry.toml`.",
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

/// Breaks: ask solc for the tests; or leave out a library.
#[test]
fn solc_gets_the_text_of_the_contracts_and_of_what_they_import() {
    let clone = Clone::new();
    clone.read(&clone.commit(&[])).expect("an index");
    let asked = clone.asked();
    for (file, _) in FILES.iter().filter(|(file, _)| file.ends_with(".sol")) {
        let named = asked.contains(&format!("\"{file}\":{{\"content\""));
        assert_eq!(named, !file.contains("test"), "{file}");
    }
    assert!(asked.contains(r#""evmVersion":"cancun""#), "{asked}");
    assert!(
        asked.contains(r#""remappings":["kit/=lib/kit/src/"]"#),
        "{asked}"
    );
}

/// Breaks: start a program that the settings name; or follow a path out of the repository.
#[test]
fn what_leads_out_of_the_repository_is_refused() {
    let clone = Clone::new();
    let refused = |file: &str, old: &str, new: &str| {
        let head = clone.commit(&[(file, old, new)]);
        clone.read(&head).expect_err("no index").to_string()
    };
    let why = refused("foundry.toml", "\"0.8.33\"", "\"../../solc\"");
    assert_eq!(why, "the contracts' foundry.toml names no version of solc");
    let why = refused("foundry.toml", "src = \"src\"", "src = \"../../src\"");
    assert!(why.contains("out of their repository"), "{why}");
    assert_eq!(clone.asked(), "");
}

/// Break: take a link for a compiler.
#[test]
fn a_compiler_is_a_file_that_forge_installed() {
    let clone = Clone::new();
    let program = clone.home.path().join(KEPT).join("solc-0.8.33");
    fs::remove_file(&program).expect("removed");
    symlink(Path::new(FIXTURES).join("solc"), &program).expect("a link");
    let refused = clone.read(&clone.commit(&[])).expect_err("no index");
    assert!(
        matches!(refused, NoPart::NotInstalled { .. }),
        "{refused:?}"
    );
    assert_eq!(
        refused.to_string(),
        "solc 0.8.33 is not installed, by which the contracts are read; `svm install 0.8.33` installs it"
    );
    assert_eq!(clone.asked(), "");
}

/// Breaks: take the newest compiler, whatever the contracts allow; or let a contract that asks for another version than what it
/// imports take the others along.
#[test]
fn without_a_version_in_the_settings_the_contracts_name_it() {
    let clone = Clone::new();
    // One that would refuse them, were it started.
    let newer = clone.home.path().join(".svm/0.8.34");
    write(&newer, "solc-0.8.34", "no program");
    let unpinned = ("foundry.toml", "solc = \"0.8.33\"\n", "");
    let pragma = "pragma solidity ^0.8.20;";
    let old = ("src/Roots.sol", pragma, "pragma solidity >=0.8.0 <0.8.34;");
    clone
        .read(&clone.commit(&[unpinned, old]))
        .expect("0.8.33 is the newest that fits");
    let new = ("src/Roots.sol", pragma, "pragma solidity ^0.9.1;");
    fs::remove_dir_all(&newer).expect("it goes");
    let text = clone.text(&Machine::default(), &clone.commit(&[unpinned, new]));
    let said = "The contracts in `chain/src/Roots.sol` were not read: no version of solc is known that fits ^0.8.20 and ^0.9.1, which the contracts ask for together.";
    assert!(text.contains("Shop::pay") && text.contains(said), "{text}");
}

/// Breaks: fetch a library that is there; or fetch by another way than https.
#[test]
fn a_library_of_its_own_is_fetched_once_by_its_commit() {
    let whole = Clone::new();
    let whole = whole.text(&Machine::default(), &whole.commit(&[]));
    let clone = Clone::new();
    let (head, kit) = clone.commit_apart("git@github.com:ada/kit.git");
    let machine = Machine {
        serves: vec![(KIT, kit.path().to_owned())],
        ..Machine::default()
    };
    let apart = clone.text(&machine, &head);
    let after = |text: &str| {
        let (_, items) = text.split_once("\"items\"").expect("items");
        items.to_owned()
    };
    assert_eq!(after(&apart), after(&whole));
    clone.text(&machine, &head);
    assert_eq!(*machine.fetched.lock().expect("them"), [KIT]);
}

/// Breaks: ask any address; or refuse all contracts for one library.
#[test]
fn a_library_that_is_not_to_be_had_is_named() {
    for address in [
        "https://github.com/ada/gone",
        "https://10.0.0.1/ada/kit",
        "https://github.com@example.org/ada/kit",
        "--upload-pack=/bin/sh",
        "../kit",
    ] {
        let clone = Clone::new();
        let (head, _kit) = clone.commit_apart(address);
        let machine = Machine::default();
        let text = clone.text(&machine, &head);
        assert!(
            text.contains("The library `chain/lib/kit` was not read"),
            "{text}"
        );
        assert!(
            text.contains("such as `kit/Kit.sol` in chain/src/"),
            "{text}"
        );
        let asked = clone.asked();
        assert!(
            asked.contains("Diamond.sol") && !asked.contains("Shop.sol"),
            "{asked}"
        );
        let fetched = machine.fetched.lock().expect("them").len();
        assert_eq!(fetched, usize::from(address.ends_with("gone")), "{address}");
    }
}

/// Breaks: mount a library in a library without an end; or however many there are.
#[test]
fn libraries_too_deep_or_too_many_are_named() {
    const DEEP: [&str; 5] = [
        "https://github.com/ada/one",
        "https://github.com/ada/two",
        "https://github.com/ada/three",
        "https://github.com/ada/four",
        "https://github.com/ada/five",
    ];
    let mut machine = Machine::default();
    let mut folders = Vec::new();
    let mut below: Option<(&str, Sha)> = None;
    for address in DEEP.iter().rev() {
        let kit = tempfile::tempdir().expect("a folder");
        kit.path().init("main");
        write(kit.path(), "Kit.sol", "library Kit {}\n");
        let module = below
            .as_ref()
            .map(|(address, commit)| ("in".to_owned(), *address, commit.as_str()));
        let commit = kit.path().commit_with(module.as_slice());
        machine.serves.push((address, kit.path().to_owned()));
        folders.push(kit);
        below = Some((address, commit));
    }
    let (address, commit) = below.expect("the first");
    let refused = |modules: &[(String, &str, &str)], imports: &str| {
        let clone = Clone::new();
        clone.lay(&[], |_| true);
        write(clone.folder.path(), "chain/src/Many.sol", imports);
        let head = clone.folder.path().commit_with(modules);
        let text = clone.text(&machine, &head);
        let why = "was not read: it stands too deep in others, or is one of too many.";
        let gaps = text.split('"').filter(|gap| gap.ends_with(why));
        gaps.map(str::to_owned).collect::<Vec<_>>()
    };

    let deep = "import \"../lib/one/in/in/in/in/Kit.sol\";\n";
    let one = ("chain/lib/one".to_owned(), address, commit.as_str());
    let gaps = refused(&[one], deep);
    assert_eq!(gaps.len(), 1, "{gaps:?}");
    assert!(gaps[0].contains("`chain/lib/one/in/in/in/in`"), "{gaps:?}");

    let many =
        (0..49).map(|nth| (format!("chain/lib/of{nth}"), address, commit.as_str()));
    let imports = (0..49).map(|nth| format!("import \"../lib/of{nth}/Kit.sol\";\n"));
    let gaps = refused(&many.collect::<Vec<_>>(), &imports.collect::<String>());
    assert_eq!(gaps.len(), 1, "{gaps:?}");
}

/// Break: read any amount of text.
#[test]
fn contracts_of_too_much_text_are_not_read() {
    let clone = Clone::new();
    let large = "/".repeat((64 << 20) + 1);
    write(clone.folder.path(), "chain/src/Large.sol", &large);
    let refused = clone.read(&clone.commit(&[])).expect_err("no index");
    assert_eq!(refused.to_string(), "the contracts take more than 64 MB");
}

/// Break: hold all that git tells of the libraries.
#[test]
fn libraries_of_too_many_names_are_not_read() {
    let clone = Clone::new();
    let named = format!("[submodule \"kit\"]\n\tpath = {}\n", "k".repeat(16 << 20));
    write(clone.folder.path(), ".gitmodules", &named);
    let refused = clone.read(&clone.commit(&[]));
    let why = "the names of its libraries take more than 16 MB";
    assert!(
        matches!(&refused, Err(NoPart::InCommit(said)) if said == why),
        "{refused:?}"
    );
}

/// Breaks: take the first or the last line that is about an import; or hand solc a target as it is written, by which it
/// finds no file.
#[test]
fn the_longest_remapping_counts() {
    let (longest, other) = ("kit/Kit.sol=lib/kit/src/Kit.sol\n", "kit/=lib/none/\n");
    for lines in [[longest, other], [other, longest]] {
        let clone = Clone::new();
        write(clone.folder.path(), "chain/remappings.txt", &lines.concat());
        clone.read(&clone.commit(&[])).expect("an index");
        assert!(clone.asked().contains("src/Shop.sol"), "{lines:?}");
    }
    for target in ["./lib/kit/src/", "lib//kit/./src/", "lib/kit/lib/../src/"] {
        let clone = Clone::new();
        let line = format!("kit/={target}\n");
        write(clone.folder.path(), "chain/remappings.txt", &line);
        clone.read(&clone.commit(&[])).expect("an index");
        let asked = clone.asked();
        assert!(asked.contains("[\"kit/=lib/kit/src/\"]"), "{asked}");
    }
}

/// Breaks: take a refusal for now, or a machine without a network, for a library that is gone for good; or try again for
/// good what never comes.
#[test]
fn a_library_that_github_does_not_give_now_leaves_the_rest_and_is_asked_for_again() {
    let clone = Clone::new();
    let (head, _kit) = clone.commit_apart(KIT);
    let on = |says| Machine {
        says: Some(says),
        ..Machine::default()
    };
    for says in [
        "fatal: unable to access 'https://github.com/ada/kit/': Could not resolve host: github.com",
        "fatal: unable to access 'https://github.com/ada/kit/': The requested URL returned error: 429",
        "fatal: unable to access 'https://github.com/ada/kit/': The requested URL returned error: 503",
    ] {
        let text = clone.text(&on(says), &head);
        let said = "The library `chain/lib/kit` was not read: https://github.com/ada/kit, which the commit names, gave no answer now.";
        for part in ["Base::count", said, r#""later":true"#] {
            assert!(text.contains(part), "{part}: {text}");
        }
    }
    let gone = "fatal: remote error: upload-pack: not our ref 1111111111111111111111111111111111111111";
    let text = clone.text(&on(gone), &head);
    assert!(!text.contains(r#""later""#), "{text}");
    // The only contract that is read without it.
    let folder = clone.folder.path();
    folder.run(&["rm", "-q", "chain/src/Diamond.sol"]);
    folder.run(&["commit", "-q", "-m", "without it"]);
    let head = folder.head().parse().expect("a commit");
    let silent = on("fatal: Could not resolve host: github.com");
    let refused = clone.read_on(&silent, &head).expect_err("no index");
    assert!(matches!(refused, NoPart::NoNetwork(_)), "{refused:?}");
}

/// Break: follow imports without an end, with a git started for each.
#[test]
fn a_long_chain_of_imports_is_left() {
    let clone = Clone::new();
    let folder = clone.folder.path();
    for nth in 0..=101 {
        let text = format!("import \"./{}.sol\";\n", nth + 1);
        write(folder, &format!("chain/lib/long/{nth}.sol"), &text);
    }
    write(
        folder,
        "chain/src/Long.sol",
        "import \"../lib/long/0.sol\";\n",
    );
    let refused = clone.read(&clone.commit(&[])).expect_err("no index");
    assert_eq!(
        refused.to_string(),
        "the contracts import one another more than 100 files deep"
    );
}

/// Break: start git for each library, to see what it says of its own imports.
#[test]
fn more_libraries_start_git_no_more_often() {
    let gives = |count: usize| {
        let named = |nth| format!("chain/lib/kit{nth}/remappings.txt");
        let libraries = (0..count).map(|nth| (named(nth), "deep/=lib/deep/src/\n"));
        let asks = ("chain/src/Far.sol".to_owned(), "import \"far/Far.sol\";\n");
        Clone::new().gives(libraries.chain([asks]))
    };
    assert_eq!(gives(6), gives(1));
}

/// Break: start git for the settings of each project.
#[test]
fn more_projects_start_git_no_more_often() {
    let gives = |count: usize| {
        let named = |nth| (format!("zoo{nth}/foundry.toml"), "");
        Clone::new().gives((0..count).map(named))
    };
    assert_eq!(gives(6), gives(1));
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
    let text = clone.text(&Machine::default(), &clone.commit(&[]));
    assert!(text.contains("Shop::pay"), "{text}");
    let said = "The contracts in `zoo` were not read: the contracts lead out of their repository, so they are not read.";
    assert!(text.contains(said) && !text.contains("tests/zoo"), "{text}");
}

/// Break: pass over a project that holds no contract but in its tests without a word.
#[test]
fn a_project_without_contracts_is_named() {
    let clone = Clone::new();
    let folder = clone.folder.path();
    write(folder, "zoo/foundry.toml", "");
    write(folder, "zoo/test/Zoo.t.sol", "contract ZooTest {}\n");
    let text = clone.text(&Machine::default(), &clone.commit(&[]));
    let said =
        "The project in `./zoo/` holds no contracts but tests, scripts and libraries.";
    assert!(text.contains("Shop::pay") && text.contains(said), "{text}");
    assert_eq!(text.matches("holds no contracts").count(), 1, "{text}");
}

/// Breaks: pass over a contract beside the folder of the contracts without a word; or name a script, or what another project
/// below holds.
#[test]
fn a_contract_outside_of_the_folder_of_the_contracts_is_named() {
    let clone = Clone::new();
    let folder = clone.folder.path();
    write(folder, "chain/old/Till.sol", "contract Till {}\n");
    write(folder, "chain/script/Lay.s.sol", "contract Lay {}\n");
    write(folder, "chain/zoo/hardhat.config.ts", "");
    write(folder, "chain/zoo/contracts/Zoo.sol", "contract Zoo {}\n");
    let text = clone.text(&Machine::default(), &clone.commit(&[]));
    let said = "The contracts in `chain/old/Till.sol` were not read: they lie outside of `chain/src`.";
    assert!(text.contains("Shop::pay") && text.contains(said), "{text}");
}

/// Breaks: go by the usual places of tests alone, and what a contract in a folder that the settings name calls is untested,
/// and the contract itself is told as not read.
#[test]
fn a_contract_that_the_settings_name_for_a_test_is_one() {
    let clone = Clone::new();
    let folder = clone.folder.path();
    write(
        folder,
        "callers.toml",
        "[tests]\nfiles = [\"chain/checks/**\"]\n",
    );
    write(
        folder,
        "chain/checks/Late.sol",
        "contract Late {\n    function run(Shop shop) external {\n        shop.late(1);\n    }\n}\n",
    );
    let grace = ("src/Shop.sol", "3 days", "4 days");
    let base = clone.commit(&[grace]);
    write(
        folder,
        "chain/checks/Late.sol",
        "contract Late {\n    function run(Shop shop) external {\n        shop.late(2);\n    }\n}\n",
    );
    let reaches = clone.reaches_from(base, clone.commit(&[]));
    let ways = reaches.changed.iter().flat_map(|one| &one.ways);
    let ways: Vec<String> = ways.map(|way| way.told()).collect();
    assert!(
        ways.contains(&"Route Shop::late: Shop::late".to_owned()),
        "{ways:?}"
    );
    let gaps = reaches.gaps.join("\n");
    assert!(!gaps.contains("Late.sol"), "{gaps}");
}

/// Break: read the contracts by the usual rules where the project's own settings do not read, without a word.
#[test]
fn settings_that_do_not_read_are_told_for_contracts_too() {
    let clone = Clone::new();
    write(clone.folder.path(), "callers.toml", "[tests\n");
    let refused = clone.read(&clone.commit(&[])).expect_err("no index");
    let refused = refused.to_string();
    assert!(
        refused.starts_with("`callers.toml` does not read: "),
        "{refused}"
    );
}

/// What solc answers with.
#[derive(Serialize)]
struct Answered {
    sources: BTreeMap<String, Tree>,
}

impl Answered {
    /// With `library` in a file of the library, and `own` in one of the project.
    fn of(library: Vec<Part>, own: Vec<Part>) -> Answered {
        let tree = |nodes| Tree {
            ast: Part {
                nodes,
                ..Part::of("SourceUnit", -1)
            },
        };
        Answered {
            sources: [
                ("lib/kit/src/Kit.sol".to_owned(), tree(library)),
                ("src/Shop.sol".to_owned(), tree(own)),
            ]
            .into(),
        }
    }

    /// Why the contracts are not read where solc answers so.
    fn refused(&self) -> String {
        let clone = Clone::new();
        let trees = serde_json::to_vec(self).expect("text");
        let kept = clone.home.path().join(KEPT).join("trees.json");
        fs::write(kept, trees).expect("written");
        match clone.read(&clone.commit(&[])) {
            Err(why) => why.to_string(),
            Ok(index) => {
                String::from_utf8(index.written().expect("it writes")).expect("text")
            }
        }
    }
}

#[derive(Serialize)]
struct Tree {
    ast: Part,
}

/// A node of solc's tree.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Part {
    node_type: &'static str,
    id: i64,
    src: &'static str,
    name: String,
    kind: &'static str,
    visibility: &'static str,
    implemented: bool,
    function_selector: Option<&'static str>,
    linearized_base_contracts: Vec<i64>,
    referenced_declaration: Option<i64>,
    type_identifier: &'static str,
    expression: Option<Box<Part>>,
    nodes: Vec<Part>,
}

impl Part {
    fn of(node_type: &'static str, id: i64) -> Part {
        Part {
            node_type,
            id,
            src: "0:1:0",
            name: format!("n{id}"),
            ..Part::default()
        }
    }

    fn contract(id: i64, above: &[i64], nodes: Vec<Part>) -> Part {
        Part {
            kind: "contract",
            linearized_base_contracts: [&[id], above].concat(),
            nodes,
            ..Part::of("ContractDefinition", id)
        }
    }

    /// A call of the function `id` on what is of the type `on`.
    fn call(id: i64, on: &'static str) -> Part {
        Part {
            referenced_declaration: Some(id),
            expression: Some(Box::new(Part {
                type_identifier: on,
                ..Part::of("Identifier", 0)
            })),
            ..Part::of("MemberAccess", 0)
        }
    }

    /// A function that anybody may call by the same four bytes, with `nodes` in it.
    fn function(id: i64, nodes: Vec<Part>) -> Part {
        Part {
            kind: "function",
            visibility: "public",
            implemented: true,
            function_selector: Some("aabbccdd"),
            nodes,
            ..Part::of("FunctionDefinition", id)
        }
    }
}

/// Breaks: hold each function once more for each contract that inherits it; each call for each function that may answer it;
/// or what each function of a library reaches in each contract, however many they are.
#[test]
fn contracts_that_all_lead_to_each_other_are_not_followed() {
    let many = 1_500;
    let inherited = {
        let functions = (1..=many).map(|id| Part::function(id, Vec::new()));
        let below = (1..=many).map(|id| Part::contract(many + id, &[0], Vec::new()));
        let base = Part::contract(0, &[], functions.collect());
        [base].into_iter().chain(below).collect::<Vec<Part>>()
    };
    let any = "t_contract$_Any";
    let called = {
        let function = |id| Part::function(id, vec![Part::call(1, any)]);
        vec![Part::contract(0, &[], (1..=many).map(function).collect())]
    };
    let (library, through) = {
        let answers = (1..=200).map(|id| Part::function(id, Vec::new()));
        let library = 1_001..=1_100;
        let calls = library.clone().map(|id| Part::call(id, "t_type"));
        let base =
            Part::contract(2_000, &[], vec![Part::function(2_001, calls.collect())]);
        let below = (3_001..=3_200).map(|id| Part::contract(id, &[2_000], Vec::new()));
        let own = [Part::contract(0, &[], answers.collect()), base];
        let library = library.map(|id| Part::function(id, vec![Part::call(1, any)]));
        (
            vec![Part::contract(1_000, &[], library.collect())],
            own.into_iter().chain(below).collect::<Vec<Part>>(),
        )
    };
    for (library, nodes) in [
        (Vec::new(), inherited),
        (Vec::new(), called),
        (library, through),
    ] {
        let why = Answered::of(library, nodes).refused();
        let said = "the contracts lead to each other in more than 2000000 ways";
        assert!(why.contains(said), "{why}");
    }
}

/// Breaks: tell each function with the name of its contract, however long that is; with its own; or with its file's.
#[test]
fn a_name_that_is_too_long_is_refused() {
    let long = "a".repeat(1_001);
    let contract = Part::contract(0, &[], vec![Part::function(1, Vec::new())]);
    let mut function = contract.clone();
    function.nodes[0].name.clone_from(&long);
    let contract = Part {
        name: long.clone(),
        ..contract
    };
    let [contract, function] =
        [contract, function].map(|one| Answered::of(Vec::new(), vec![one]));
    let mut file = Answered::of(Vec::new(), vec![Part::function(1, Vec::new())]);
    let tree = file.sources.remove("src/Shop.sol").expect("the tree");
    file.sources.insert(long, tree);
    for answered in [contract, function, file] {
        let why = answered.refused();
        let said = "a name in the contracts has more than 1000 bytes";
        assert!(why.contains(said), "{why}");
    }
}

/// Break: start solc with the environment of its caller.
#[test]
fn solc_gets_nothing_of_its_caller_s_environment() {
    let clone = Clone::new();
    clone.read(&clone.commit(&[])).expect("an index");
    let had = clone.kept.path().join("empty/had.txt");
    let had = fs::read_to_string(had).expect("its environment");
    // What a shell sets by itself.
    let own = ["PWD=", "OLDPWD=", "SHLVL=", "_=", "PATH="];
    let given = had
        .lines()
        .filter(|line| !own.iter().any(|one| line.starts_with(one)));
    assert_eq!(given.collect::<Vec<_>>(), [""; 0]);
}

/// Break: count no text of the tests.
#[test]
fn tests_of_too_much_text_are_not_read() {
    let clone = Clone::new();
    let large = "/".repeat(1 << 20);
    for nth in 0..65 {
        write(
            clone.folder.path(),
            &format!("chain/test/{nth}.t.sol"),
            &large,
        );
    }
    let refused = clone.read(&clone.commit(&[])).expect_err("no index");
    assert_eq!(refused.to_string(), "the contracts take more than 64 MB");
}
