//! `co pr link` and the guards that a change adds to a contract: first the run that tries them, then the question.

use co_fixtures::github::APP_LOGIN;
use std::{
    fs,
    path::Path,
};

use co_core::{
    At,
    Build,
    Command,
    CommandRunner,
    Done,
    Home,
    RunError,
    System,
    daemon::{
        Request,
        Route as _,
    },
};
use co_fixtures::{
    Program as _,
    github::Repo as _,
    renamed::Renamed,
    tasks::REPO,
};
use co_lints::{
    LintRules,
    Linted,
    Solidity,
    Switched,
    Texts,
};
use co_run::{
    End,
    Entry,
    InTurn,
    Lane,
    What,
};
use co_watch::lints::LintRoute;
use jiff::Timestamp;
use serde_json::value::RawValue;
use sha2::{
    Digest as _,
    Sha256,
};

use crate::{
    pr::{
        Author,
        BRANCH,
        Case,
        NEW,
    },
    stand_in::{
        Answer,
        StandIn,
    },
};

const FORGE: &str =
    r#"{"src":"src","remappings":[],"solc":"0.8.33","evm_version":"osaka"}"#;
const VAULT: &str = include_str!("../../../co-lints/tests/lints/guards/Vault.sol");
const OWN: &str = include_str!("../../../co-lints/tests/lints/guards/lib/Own.sol");
const TREES: &str = include_str!("../../../co-lints/tests/lints/guards/trees.json");

/// Stands in for forge and solc.
struct Printed;

impl CommandRunner for Printed {
    fn run(&self, command: &Command<'_>) -> Result<Done, RunError> {
        let program = command.argv().first().expect("a program").clone();
        let text = if program.ends_with("forge") {
            FORGE
        } else {
            TREES
        };
        Ok(Done {
            program,
            code: Some(0),
            signal: None,
            stdout: text.into(),
            stderr: Vec::new(),
        })
    }
}

/// Breaks: say nothing where no machine tries them; ask before the run has ended; ask about a guard that a test noticed;
/// add a second run for the same files; or take one that died for one that tried them.
#[test]
fn a_link_asks_about_the_guards_that_the_ended_run_found_no_test_for() {
    let company = Renamed::open().expect("a company");
    company.at("").init("main");
    company
        .at("bin/co")
        .copy_of(Path::new(env!("CARGO_BIN_EXE_co")))
        .expect("the program");
    let mut case = Case::alone();
    case.program = company.at("bin/co");
    let daemon = StandIn {
        home: case.home.path(),
        tasks: case.folder.root(),
    };
    daemon.serve(|asked: Request<Box<RawValue>>| match asked.route.as_str() {
        LintRoute::NAME => Answer::of(&Linted::default()),
        // Its queue is empty.
        _ => Answer::of(&[(); 0]),
    });
    let compiler = case.home.path().join(".svm/0.8.33");
    fs::create_dir_all(&compiler).expect("a folder");
    let prints = |text: &str| format!("#!/bin/sh\ncat <<'EOF'\n{text}\nEOF\n");
    let tools = [
        (case.tools.path().join("forge"), FORGE),
        (compiler.join("solc-0.8.33"), TREES),
    ];
    for (tool, text) in &tools {
        tool.script(&prints(text)).expect("a program");
    }
    let solc = fs::read(&tools[1].0).expect("the compiler");
    let sum = hex::encode(Sha256::digest(solc));
    let settings = format!("[solc]\n\"0.8.33\" = [\"{sum}\"]\n");
    fs::write(company.at("build/lints.toml"), settings).expect("the settings");
    let rules = LintRules::of(&Build::at(company.at("build"))).expect("they read");

    let clone = tempfile::tempdir().expect("a clone");
    let clone = &clone.path().canonicalize().expect("its folder");
    clone.init("main");
    clone.run(&["config", "user.email", "t@t"]);
    let url = format!("https://github.com/{REPO}.git");
    clone.run(&["config", "remote.origin.url", &url]);
    for folder in ["chain/lib", "chain/src"] {
        fs::create_dir_all(clone.join(folder)).expect("a folder");
    }
    fs::write(clone.join("chain/foundry.toml"), "\n").expect("the settings");
    fs::write(clone.join("chain/lib/Own.sol"), OWN).expect("a library");
    clone.commit_paths(&["chain"], "a project");
    let base = clone.head();
    let main = "refs/remotes/origin/main";
    clone.run(&["update-ref", main, &base]);
    clone.run(&["symbolic-ref", "refs/remotes/origin/HEAD", main]);
    clone.run(&["checkout", "--quiet", "-b", BRANCH]);
    fs::write(clone.join("chain/src/Vault.sol"), VAULT).expect("a contract");
    clone.commit_paths(&["chain"], "a vault");
    let head = clone.head();
    // The lints read no request from outside the company.
    let author = Author {
        login: APP_LOGIN,
        is_bot: true,
    };
    case.gh_by(&head, &base, &author);
    let link = || {
        let ran = case.co("developer", &["pr", "link", &case.task, NEW], clone);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        ran.out
    };
    let said = link();
    assert!(
        said.contains("the guards below ./chain/: no other machine takes the runs of"),
        "{said}"
    );

    let switched = switched(clone, case.home.path(), &rules);
    let commit = head.parse().expect("a commit");
    let (tree, laid) = InTurn::trees(&System::default(), clone, &commit, &switched.files)
        .expect("the trees");
    let turn = InTurn {
        tree: laid,
        option: Switched::OPTION.to_owned(),
        first: Switched::first(),
        words: switched.words(),
    };
    let at = At::from(Timestamp::now());
    let mut entry = Entry {
        v: 1,
        id: 1,
        what: What {
            owner: "dry-developer".to_owned(),
            task: None,
            row: None,
            repo: REPO.parse().ok(),
            clone: clone.clone(),
            folder: "chain".into(),
            commit: Some(commit),
            branch: None,
            tree: Some(tree),
            command: ["forge", "test"].map(str::to_owned).into(),
            lane: Lane::Away,
            front: None,
            alone: false,
            mac: None,
            server: Some("it tries them".to_owned()),
            public: false,
            part: None,
            in_turn: Some(turn),
            github: None,
        },
        added: at,
        process: None,
        started: Some(at),
        place: Some(1),
        quiet: false,
        slow_server: None,
        shut: None,
        ended: Some(at),
        end: Some(End::Failed(Some(1))),
    };
    let runs = Home::at(case.home.path()).work().join("runs");
    fs::create_dir_all(&runs).expect("a folder");
    let mut ends = |end: Option<End>, log: &str| {
        entry.end = end;
        let text = serde_json::to_string(&entry).expect("a run");
        fs::write(runs.join("1.json"), text).expect("a run");
        fs::write(runs.join("1.log"), log).expect("its output");
        link()
    };
    let said = ends(Some(End::Failed(Some(1))), "error: it does not build\n");
    assert!(said.contains("run 1 did not try them"), "{said}");
    for none in [None, Some(End::Refused)] {
        let said = ends(none, "");
        assert!(
            said.contains("no other machine takes the runs of"),
            "{said}"
        );
    }
    let tried = "\nin turn: 9\n1 missed\n2 noticed\n3 missed\n4 noticed\n5 noticed\n\
                 6 noticed\n7 noticed\n8 unsure\n";
    let said = ends(Some(End::Passed), tried);
    for words in [
        "Which test do you add, or why can the guard go?",
        "chain/src/Vault.sol:13",
        "chain/src/Vault.sol:17",
        "1 of the guards below ./chain/:",
    ] {
        assert!(said.contains(words), "{words}\n{said}");
    }
    assert!(!said.contains("chain/src/Vault.sol:15"), "{said}");
    assert!(!runs.join("2.json").exists());
}

/// The project of `clone` with its switches, as `co` lays them.
fn switched(clone: &Path, home: &Path, rules: &LintRules) -> Switched {
    let settings = ("chain/foundry.toml".to_owned(), "\n".to_owned());
    let library = ("chain/lib/Own.sol".to_owned(), OWN.to_owned());
    let before = Texts::from([settings, library]);
    let mut after = before.clone();
    after.insert("chain/src/Vault.sol".to_owned(), VAULT.to_owned());
    let contracts = Solidity {
        clone,
        home,
        runner: &Printed,
        rules,
    };
    let mut read = contracts.read(&before, &after);
    read.switched.pop().expect("a project")
}
