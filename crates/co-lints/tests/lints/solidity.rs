//! What the lints find in contracts, from the tree that solc printed of `contracts/`.

use std::{
    fs,
    path::Path,
    sync::LazyLock,
};

use co_core::{
    Build,
    Command,
    CommandRunner,
    Done,
    RunError,
};
use co_lints::{
    LintRules,
    Linted,
    Solidity,
    Texts,
};

const CHECKS: &str = include_str!("contracts/Checks.sol");
const HOLES: &str = include_str!("contracts/Holes.sol");
const TREES: &str = include_str!("contracts/trees.json");
pub(crate) const FORGE: &str =
    r#"{"src":"src","remappings":[],"solc":"0.8.33","evm_version":"osaka"}"#;

/// The sha256 of the empty file that stands for a compiler.
const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
/// Rules that let it start.
static RULES: LazyLock<LintRules> = LazyLock::new(|| rules(&solc(EMPTY)));

/// The settings that let the file with `sum` start as solc 0.8.33.
fn solc(sum: &str) -> String {
    format!("[solc]\n\"0.8.33\" = [\"{sum}\"]\n")
}

fn rules(settings: &str) -> LintRules {
    let build = tempfile::tempdir().expect("a folder");
    fs::write(build.path().join("lints.toml"), settings).expect("the settings");
    LintRules::of(&Build::at(build.path())).expect("they read")
}

/// Stands in for forge, which prints its first text, and for solc, which prints its second whatever it is asked.
pub(crate) struct Printed(pub(crate) &'static str, pub(crate) &'static str);

impl CommandRunner for Printed {
    fn run(&self, command: &Command<'_>) -> Result<Done, RunError> {
        let program = command.argv().first().expect("a program").clone();
        let is_forge = program.ends_with("forge");
        let text = if is_forge { self.0 } else { self.1 };
        Ok(Done {
            program,
            code: Some(0),
            signal: None,
            stdout: text.into(),
            stderr: Vec::new(),
        })
    }
}

impl Printed {
    /// A clone whose project lies below `chain/`.
    pub(crate) fn contracts(&self) -> Solidity<'_> {
        let home = Path::new(env!("CARGO_TARGET_TMPDIR"));
        let compiler = home.join(".svm/0.8.33");
        fs::create_dir_all(&compiler).expect("a folder");
        fs::write(compiler.join("solc-0.8.33"), "").expect("a file");
        Solidity {
            clone: home,
            home,
            runner: self,
            rules: &RULES,
        }
    }

    /// The texts of the project's `files`, with its settings.
    pub(crate) fn texts(files: &[(&str, &str)]) -> Texts {
        let files = files.iter().chain(&[("foundry.toml", "")]);
        files
            .map(|(path, text)| (format!("chain/{path}"), (*text).to_owned()))
            .collect()
    }

    /// What a change from `before` to `after` adds, each a list of files with their texts.
    fn finds(&self, before: &[(&str, &str)], after: &[(&str, &str)]) -> Linted {
        self.contracts()
            .read(&Printed::texts(before), &Printed::texts(after))
            .linted
    }
}

/// What the file `path` with `text` adds, by the key of each find.
fn added(path: &str, text: &str) -> Vec<String> {
    let all = Printed(FORGE, TREES).finds(&[], &[(path, text)]);
    assert_eq!(all.unread, [""; 0]);
    all.finds.into_iter().map(|found| found.find.key).collect()
}

/// Break: any rule of a hole; or run no function that an entry calls; or take a call of a member for one of the caller.
#[test]
fn each_classic_hole_is_named_and_its_safe_twin_is_not() {
    assert_eq!(
        added("src/Holes.sol", HOLES),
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
    let all = Printed(FORGE, TREES).finds(&[], &[("src/Checks.sol", CHECKS)]);
    let says: Vec<String> = all.finds.iter().map(ToString::to_string).collect();
    assert_eq!(
        says,
        [
            "chain/src/Checks.sol:15: `setFee` changes `fee`, which `allowDiscount` checks at src/Checks.sol:22 before it stores `discounts`",
            "chain/src/Checks.sol:16: `setShare` changes `share`, which `allowDiscount` checks at src/Checks.sol:23 before it stores `discounts`",
        ]
    );
}

/// Break: compare nothing with the side before.
#[test]
fn what_stood_before_the_change_is_no_find() {
    let before = [("src/Holes.sol", HOLES)];
    let after = [("src/Holes.sol", HOLES), ("src/Checks.sol", CHECKS)];
    let all = Printed(FORGE, TREES).finds(&before, &after);
    let files: Vec<&str> = all.finds.iter().map(|found| found.file.as_str()).collect();
    assert_eq!(files, ["chain/src/Checks.sol"; 2]);
}

/// Break: read the tests of a project too.
#[test]
fn a_contract_of_the_tests_is_not_read() {
    assert_eq!(added("src/test/Holes.sol", HOLES), [""; 0]);
    assert_eq!(added("src/Holes.t.sol", HOLES), [""; 0]);
    assert_eq!(added("script/Holes.sol", HOLES), [""; 0]);
}

/// Break: look for the folder `.` in a path.
#[test]
fn contracts_beside_the_settings_are_read() {
    let forge = r#"{"src":"./","remappings":[],"solc":"0.8.33","evm_version":null}"#;
    let all = Printed(forge, TREES).finds(&[], &[("src/Checks.sol", CHECKS)]);
    assert_eq!(all.finds.len(), 2);
}

/// Breaks: start the program that `foundry.toml` names; or say nothing of a project that did not read.
#[test]
fn a_project_that_does_not_read_says_why() {
    let path = r#"{"src":"src","remappings":[],"solc":"./solc","evm_version":null}"#;
    let refused = r#"{"errors":[{"severity":"error","message":"no such file","formattedMessage":"Error: lib/token.sol not found\n"}]}"#;
    for (forge, solc, why) in [
        (
            path,
            TREES,
            "foundry.toml names no version of solc, such as solc = \"0.8.33\"",
        ),
        (
            FORGE,
            refused,
            "solc refuses them: Error: lib/token.sol not found",
        ),
    ] {
        let all = Printed(forge, solc).finds(&[], &[("src/Holes.sol", HOLES)]);
        assert_eq!(all.unread, [format!("the contracts below ./chain/: {why}")]);
        assert_eq!((all.finds.len(), all.read.len()), (0, 0));
    }
}

/// Break: tell of the side before as if it were the change's own text.
#[test]
fn a_side_before_that_does_not_read_is_named_as_that() {
    let refused = r#"{"errors":[{"severity":"error","message":"no","formattedMessage":"Error: the old pragma\n"}]}"#;
    let before = [("src/Checks.sol", CHECKS)];
    let after = [("src/Holes.sol", HOLES)];
    let all = Printed(FORGE, refused).finds(&before, &after);
    assert_eq!(
        all.unread,
        [
            "the contracts below ./chain/: as they stood before the change, with the settings and the libraries of now: solc refuses them: Error: the old pragma"
        ]
    );
}

/// Breaks: start a compiler whose file is another than the settings name, or one of a version that they do not name; or
/// call its contracts read.
#[test]
fn a_compiler_starts_only_with_a_sum_that_the_settings_name() {
    let other = "0".repeat(64);
    for settings in [String::new(), solc(&other)] {
        let rules = rules(&settings);
        // What it would print is no answer of solc.
        let printed = Printed(FORGE, "it started");
        let contracts = Solidity {
            rules: &rules,
            ..printed.contracts()
        };
        let after = Printed::texts(&[("src/Holes.sol", HOLES)]);
        let all = contracts.read(&Printed::texts(&[]), &after).linted;
        assert!(all.read.is_empty() && all.finds.is_empty());
        let [why] = &all.unread[..] else {
            panic!("one project: {:?}", all.unread)
        };
        assert!(why.contains("no sum of solc 0.8.33 is known"), "{why}");
        assert!(why.contains(EMPTY), "{why}");
    }
}
