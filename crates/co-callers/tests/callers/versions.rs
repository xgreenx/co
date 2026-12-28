//! Contracts without settings, by the versions of solc that they ask for.

use crate::{
    code::write,
    contracts::Clone,
};
use co_callers::Index;
use co_core::Sha;
use co_fixtures::github::Repo as _;
use serde::Serialize;
use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::PermissionsExt as _,
};

const FEES: (&str, &str) = (
    "contracts/Fees.sol",
    include_str!("versions/contracts/Fees.sol"),
);
const NEW: (&str, &str) = (
    "contracts/New.sol",
    include_str!("versions/contracts/New.sol"),
);
const OLD: (&str, &str) = (
    "contracts/Old.sol",
    include_str!("versions/contracts/Old.sol"),
);
const NEW_TREES: &str = include_str!("versions/new.json");
const OLD_TREES: &str = include_str!("versions/old.json");
/// What solc answers that refuses what it is asked.
#[derive(Serialize)]
struct Refused<'r> {
    errors: [Fault<'r>; 1],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Fault<'r> {
    message: &'r str,
    error_code: &'static str,
    severity: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_location: Option<Location<'r>>,
}

#[derive(Serialize)]
struct Location<'r> {
    file: &'r str,
}

/// The answer of a solc that finds a fault in `file`, or in none.
pub(crate) fn fault(file: Option<&str>, message: &str) -> String {
    let refused = Refused {
        errors: [Fault {
            message,
            error_code: "4907",
            severity: "error",
            source_location: file.map(|file| Location { file }),
        }],
    };
    serde_json::to_string(&refused).expect("text")
}

impl Clone {
    /// A commit of `files` alone.
    fn alone(&self, files: &[(&str, &str)]) -> Sha {
        let folder = self.folder.path();
        for entry in fs::read_dir(folder).expect("a folder") {
            let entry = entry.expect("an entry");
            if entry.file_name() == ".git" {
                continue;
            }
            match entry.file_type().expect("a kind").is_dir() {
                true => fs::remove_dir_all(entry.path()).expect("it goes"),
                false => fs::remove_file(entry.path()).expect("it goes"),
            }
        }
        for (path, text) in files {
            write(folder, path, text);
        }
        folder
            .commit_all("the contracts")
            .parse()
            .expect("a commit")
    }

    /// Puts a solc of `version` there, which keeps its words and answers `trees`; or the first of `unless` whose word stands in
    /// what it is asked.
    pub(crate) fn answers(&self, version: &str, trees: &str, unless: &[(&str, &str)]) {
        let kept = format!(".svm/{version}");
        let home = self.home.path();
        write(home, &format!("{kept}/trees.json"), trees);
        let mut script = "#!/bin/sh\nat=$(dirname \"$0\")\necho \"$@\" > \"$at/words.txt\"\ncat > \"$at/asked.json\"\n".to_owned();
        for (nth, (word, answer)) in unless.iter().enumerate() {
            write(home, &format!("{kept}/{nth}.json"), answer);
            script.push_str(&format!(
                "if grep -qF '{word}' \"$at/asked.json\"; then cat \"$at/{nth}.json\"; exit; fi\n"
            ));
        }
        script.push_str("cat \"$at/trees.json\"\n");
        let program = format!("{kept}/solc-{version}");
        write(home, &program, &script);
        let may = fs::Permissions::from_mode(0o755);
        fs::set_permissions(home.join(&program), may).expect("it may start");
    }

    /// What the solc of `version` has in its file `name`.
    fn kept_by(&self, version: &str, name: &str) -> String {
        let kept = self.home.path().join(".svm").join(version);
        fs::read_to_string(kept.join(name)).expect("it was started")
    }

    fn index(&self, files: &[(&str, &str)]) -> Index {
        self.read(&self.alone(files)).expect("an index")
    }
}

/// A clone with the compilers of both versions.
fn of_both() -> Clone {
    let clone = Clone::new();
    clone.answers("0.8.33", NEW_TREES, &[]);
    clone.answers("0.8.15", OLD_TREES, &[]);
    clone
}

trait Written {
    /// What is kept of it.
    fn text(&self) -> String;
}

impl Written for Index {
    fn text(&self) -> String {
        String::from_utf8(self.written().expect("it writes")).expect("text")
    }
}

/// Breaks: read no contract without a `foundry.toml`; read all by one compiler; or lose who calls a contract from one
/// that another compiler reads.
#[test]
fn a_contract_that_two_versions_read_leads_up_to_the_callers_of_both() {
    let clone = of_both();
    for (now, before, door) in [
        ("price / 100", "price / 99", "New::sell"),
        ("price / 50", "price / 49", "Old::sell"),
    ] {
        let base = FEES.1.replace(now, before);
        let base = clone.alone(&[(FEES.0, &base), NEW, OLD]);
        let head = clone.alone(&[FEES, NEW, OLD]);
        let reaches = clone.reaches_from(base, head);
        let [one] = reaches.changed.as_slice() else {
            panic!("one changed name: {:?}", reaches.changed);
        };
        let doors = one.ways.iter().map(|way| way.entry.name.as_str());
        assert_eq!(doors.collect::<Vec<_>>(), [door], "{}", one.name);
    }
}

/// Breaks: name what a contract uses that another compiler reads; or name a find once for each compiler.
#[test]
fn a_contract_that_two_versions_read_is_judged_once_by_all_who_use_it() {
    let clone = of_both();
    let before = clone.index(&[("contracts/Bare.sol", "")]);
    let after = clone.index(&[FEES, NEW, OLD]);
    let finds = after.brings(&before, &BTreeSet::from([FEES.0]));
    let finds = finds.expect("the lints looked");
    let finds: Vec<(&str, &str)> = finds
        .iter()
        .map(|find| (find.lint.as_str(), find.key.as_str()))
        .collect();
    assert_eq!(finds, [("unused-code", "Fees::lost")]);
}

/// Breaks: begin the imports of a Hardhat project at the top of the repository; ask for its packages or its tests; or pass
/// over a folder `lib` of its own contracts.
#[test]
fn a_hardhat_project_is_read_from_its_folder() {
    let clone = of_both();
    let math = "pragma solidity ^0.8.20;\nlibrary Math {}\n";
    let index = clone.index(&[
        ("web/hardhat.config.ts", ""),
        ("web/contracts/New.sol", NEW.1),
        ("web/contracts/Fees.sol", FEES.1),
        ("web/contracts/lib/Math.sol", math),
        ("web/node_modules/kit/Kit.sol", math),
        ("web/test/New.t.sol", math),
    ]);
    let index = index.text();
    assert!(index.contains("web/contracts/New.sol"), "{index}");
    let asked = clone.kept_by("0.8.33", "asked.json");
    for (file, is_asked) in [
        ("contracts/New.sol", true),
        ("contracts/lib/Math.sol", true),
        ("node_modules/kit/Kit.sol", false),
        ("test/New.t.sol", false),
    ] {
        let named = asked.contains(&format!("\"{file}\":{{\"content\""));
        assert_eq!(named, is_asked, "{file}");
    }
}

/// Break: pass over a change of the file that marks where a project's imports begin.
#[test]
fn a_change_of_the_settings_of_hardhat_is_said() {
    let clone = of_both();
    let holding = |settings: &str| {
        clone.alone(&[
            ("web/hardhat.config.ts", settings),
            ("web/contracts/New.sol", NEW.1),
            ("web/contracts/Fees.sol", FEES.1),
        ])
    };
    let reaches =
        clone.reaches_from(holding("export {}\n"), holding("export default 1\n"));
    let said = "What the contracts are compiled with changes, whom that meets is not known: `web/hardhat.config.ts`.";
    assert!(
        reaches.gaps.iter().any(|gap| gap == said),
        "{:?}",
        reaches.gaps
    );
}

/// Break: keep the guards of contracts that forge cannot test.
#[test]
fn only_a_project_of_foundry_has_guards_to_try() {
    let clone = Clone::new();
    clone.answers("0.8.33", include_str!("solidity/trees.json"), &[]);
    let unused = ("src/Unused.sol", include_str!("solidity/src/Unused.sol"));
    let none = r#""guards":[]"#;
    assert!(clone.index(&[unused]).text().contains(none));
    assert!(
        !clone
            .index(&[unused, ("foundry.toml", "")])
            .text()
            .contains(none)
    );
}

/// Break: refuse a contract that any version may read.
#[test]
fn a_pragma_may_allow_every_version() {
    let clone = of_both();
    let any = NEW.1.replace("^0.8.20", "*");
    let index = clone.index(&[FEES, (NEW.0, &any)]).text();
    assert!(index.contains("New::sell"), "{index}");
}

/// Breaks: let a version that is not here, or that there is none of, take the other contracts along; or name no command that
/// brings it.
#[test]
fn a_version_that_is_not_here_leaves_the_others() {
    let clone = Clone::new();
    clone.answers("0.8.33", NEW_TREES, &[]);
    let torn = "pragma solidity ^0.7.0;\nimport \"./Fees.sol\";\ncontract Torn {}\n";
    let index = clone.index(&[FEES, NEW, OLD, ("contracts/Torn.sol", torn)]);
    let index = index.text();
    for said in [
        "New::sell",
        "The contracts in `contracts/Old.sol` were not read: solc 0.8.15 is not installed, by which the contracts are read; `svm install 0.8.15` installs it.",
        "The contracts in `contracts/Torn.sol` were not read: no version of solc is known that fits >=0.8.0 and ^0.7.0, which the contracts ask for together.",
    ] {
        assert!(index.contains(said), "{said}: {index}");
    }
}

/// Breaks: let a file that solc refuses take the others along; or ask only once more, where a second fault shows after the
/// first.
#[test]
fn what_solc_refuses_leaves_the_others() {
    let clone = Clone::new();
    let pragma = "pragma solidity ^0.8.20;\n";
    let [bad, worse] = ["contracts/Bad.sol", "contracts/Worse.sol"];
    let over = format!("{pragma}import \"./Bad.sol\";\n");
    let of_bad = fault(Some(bad), "Undeclared identifier.");
    let of_worse = fault(Some(worse), "Type is not convertible.");
    let named = [bad, worse].map(|file| format!("\"{file}\""));
    clone.answers(
        "0.8.33",
        NEW_TREES,
        &[(&named[0], &of_bad), (&named[1], &of_worse)],
    );
    let faulty = [
        (bad, pragma),
        (worse, pragma),
        ("contracts/Over.sol", over.as_str()),
    ];
    let index = clone.index(&[&[FEES, NEW], &faulty[..]].concat()).text();
    let said = "3 files of contracts were not read, such as `contracts/Bad.sol`: solc 0.8.33 refuses the contracts with error 4907: Undeclared identifier..";
    assert!(
        index.contains("New::sell") && index.contains(said),
        "{index}"
    );
    let alone = text(&clone.read(&clone.alone(&faulty)).expect("an index"));
    assert!(
        alone.contains(said) && !alone.contains("New::sell"),
        "{alone}"
    );
}

/// Breaks: say of what a newer solc refuses nothing of an older one; or say it where the pragma or the settings allow none.
#[test]
fn a_refusal_names_an_older_solc_where_the_contracts_allow_one() {
    let bad = "contracts/Bad.sol";
    let told = |pragma: &str, settings: &str| {
        let clone = Clone::new();
        let answer = fault(Some(bad), "Built-in unary operator.");
        let word = format!("\"{bad}\"");
        clone.answers("0.8.33", NEW_TREES, &[(&word, &answer)]);
        let text = format!("pragma solidity {pragma};\n");
        let mut files = vec![FEES, NEW, (bad, text.as_str())];
        if !settings.is_empty() {
            files.push(("foundry.toml", settings));
        }
        clone.index(&files).text().contains(
            "error 4907, and an older one that they allow may read them: Built-in",
        )
    };
    assert!(told(">=0.5.0", ""));
    assert!(!told("^0.8.0", ""));
    assert!(!told(
        ">=0.5.0",
        "[profile.default]\nsrc = \"contracts\"\nsolc = \"0.8.33\"\n"
    ));
}

/// Breaks: tell a compiler before 0.6.9 of a folder, which it refuses; or give up where one does not know the chain's rules
/// that the settings name.
#[test]
fn an_old_compiler_is_asked_for_what_it_knows() {
    let clone = Clone::new();
    let no_such_rules = fault(None, "Invalid EVM version requested.");
    let words = |version: &str| {
        clone.answers(version, NEW_TREES, &[("evmVersion", &no_such_rules)]);
        let settings = format!(
            "[profile.default]\nsrc = \"contracts\"\nsolc = \"{version}\"\nevm_version = \"cancun\"\n"
        );
        let index = clone.index(&[("foundry.toml", &settings), FEES, NEW]);
        assert!(index.text().contains("New::sell"));
        clone.kept_by(version, "words.txt")
    };
    assert_eq!(words("0.6.8"), "--standard-json\n");
    assert_eq!(words("0.6.9"), "--standard-json --base-path .\n");
}
