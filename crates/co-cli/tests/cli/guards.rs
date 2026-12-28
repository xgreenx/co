//! `co pr link` and the guards that a change adds to a contract: first the run that tries them, then the question.

use co_fixtures::github::APP_LOGIN;
use std::{
    fs,
    path::Path,
    sync::{
        Arc,
        atomic::{
            AtomicBool,
            Ordering,
        },
    },
};

use co_callers::{
    Asked,
    Build,
    Compiler,
    Opened,
    Readers,
    Shelf,
    Switched,
    Whose,
};
use co_core::{
    At,
    Home,
    System,
    daemon::{
        Request,
        Route as _,
        StoreId,
    },
};
use co_fixtures::{
    Program as _,
    github::Repo as _,
    renamed::{
        Renamed,
        TRUNK,
    },
    tasks::REPO,
};
use co_lints::{
    Linted,
    Origin,
};
use co_run::{
    Adder,
    End,
    Entry,
    InTurn,
    Lane,
    What,
};
use co_watch::lints::LintRoute;
use jiff::Timestamp;
use serde_json::value::RawValue;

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

const VAULT: &str = include_str!("../../../co-callers/tests/callers/guards/Vault.sol");
const OWN: &str = include_str!("../../../co-callers/tests/callers/guards/lib/Own.sol");
const TREES: &str = include_str!("../../../co-callers/tests/callers/guards/trees.json");

/// Breaks: say nothing where no machine tries them; ask before the run has ended; ask about a guard that a test noticed;
/// add a second run for the same files; take one that died for one that tried them; ask where a test set the block or a
/// contract reads it; start a compiler in the clone of who asks; or try them where the daemon does not know the request as ours.
#[test]
fn a_link_asks_about_the_guards_that_the_ended_run_found_no_test_for() {
    let company = Renamed::open().expect("a company");
    company.at("").init(TRUNK);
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
    let outside = Arc::new(AtomicBool::new(true));
    let is_outside = Arc::clone(&outside);
    daemon.serve(
        move |asked: Request<Box<RawValue>>| match asked.route.as_str() {
            LintRoute::NAME => Answer::of(&Linted {
                origin: match is_outside.load(Ordering::Relaxed) {
                    true => Origin::Outside,
                    false => Origin::Ours,
                },
                ..Linted::default()
            }),
            // Its queue is empty.
            _ => Answer::of(&[(); 0]),
        },
    );
    // Without the file only what refuses is asked.
    fs::write(company.at("build/lints.toml"), "").expect("the settings");
    let clone = tempfile::tempdir().expect("a clone");
    let clone = &clone.path().canonicalize().expect("its folder");
    clone.init("main");
    clone.run(&["config", "user.email", "t@t"]);
    let url = format!("https://github.com/{REPO}.git");
    clone.run(&["config", "remote.origin.url", &url]);
    for folder in ["chain/lib", "chain/src", "chain/test"] {
        fs::create_dir_all(clone.join(folder)).expect("a folder");
    }
    fs::write(clone.join("chain/foundry.toml"), "\n").expect("the settings");
    fs::write(clone.join("chain/lib/Own.sol"), OWN).expect("a library");
    // It sets the block, where each guard stands.
    fs::write(clone.join("chain/test/Dice.t.sol"), "vm.prevrandao(5);").expect("a test");
    clone.commit_paths(&["chain"], "a project");
    let base = clone.head();
    let main = "refs/remotes/origin/main";
    clone.run(&["update-ref", main, &base]);
    clone.run(&["symbolic-ref", "refs/remotes/origin/HEAD", main]);
    clone.run(&["checkout", "--quiet", "-b", BRANCH]);
    fs::write(clone.join("chain/src/Vault.sol"), VAULT).expect("a contract");
    clone.commit_paths(&["chain"], "a vault");
    let head = clone.head();
    // Nobody runs the tests of a request from outside the company.
    let author = Author {
        login: APP_LOGIN,
        is_bot: true,
    };
    case.gh_by(&head, &base, &author);
    let id = StoreId::of(case.folder.root()).expect("the store");
    let state = Home::at(case.home.path()).state_dir(&id);
    let shelf = Shelf::of(&state, &REPO.parse().expect("a repository"));
    let commit = head.parse().expect("a commit");
    let asked = Asked {
        clone,
        base: base.parse().expect("a commit"),
        head: commit,
    };
    let switched = asked.kept_on(&shelf);
    let link = || {
        let ran = case.co("developer", &["pr", "link", &case.task, NEW], clone);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        ran.out
    };
    let said = link();
    assert!(!said.contains("the guards"), "{said}");
    outside.store(false, Ordering::Relaxed);
    let said = link();
    assert!(
        said.contains("- `./chain/`: the guards: no other machine takes the runs of"),
        "{said}"
    );

    let (tree, laid) =
        InTurn::trees(&System::default(), clone, &asked.head, &switched.files)
            .expect("the trees");
    let guards = switched.words().len();
    let places = switched.finds("untested-guard", |_| true);
    let names = places
        .iter()
        .map(|find| format!("{}:{} {}", find.file, find.line, find.key));
    let turn = InTurn {
        tree: laid,
        option: Switched::OPTION.to_owned(),
        first: Switched::first(),
        words: switched.words(),
        names: names.collect(),
        sets: switched.sets_block,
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
            commit: Some(asked.head),
            of_commit: false,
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
            picked: None,
            push: None,
            trial: false,
            adder: Adder::default(),
            github: None,
        },
        added: at,
        passes: None,
        process: None,
        started: Some(at),
        place: Some(1),
        quiet: false,
        slow_server: None,
        cleared: None,
        tells: None,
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
    let tried: String = (1..=guards)
        .map(|guard| match guard {
            1 | 3 => format!("{guard} missed\n"),
            8 => format!("{guard} unsure\n"),
            _ => format!("{guard} noticed\n"),
        })
        .collect();
    let turns = format!("\nin turn: {}\n", guards + 1);
    let suite = "\nRan 1 test for test/Dice.t.sol:DiceTest\n";
    let head = format!("{suite}[SKIP] rolls() (gas: 0)\n{turns}");
    // A test that fails anyway may hold them.
    let said = ends(
        Some(End::Passed),
        &format!("{head}left out old|setUp\n{tried}"),
    );
    assert!(
        said.contains("old, setUp fail with every guard on too"),
        "{said}"
    );
    assert!(!said.contains("You decide."), "{said}");
    let said = ends(
        Some(End::Passed),
        &format!("{suite}[PASS] rolls() (gas: 1)\n{turns}{tried}"),
    );
    assert!(
        said.contains("chain/test/Dice.t.sol set the block, where each guard stands"),
        "{said}"
    );
    assert!(!said.contains("You decide."), "{said}");
    let said = ends(Some(End::Passed), &format!("{head}{tried}"));
    for words in [
        "You decide.",
        "chain/src/Vault.sol:13",
        "chain/src/Vault.sol:17",
        "- `./chain/`: the tests came to no end without 1 of the guards there",
        "look at these by hand",
        "a revert in assembly",
    ] {
        assert!(said.contains(words), "{words}\n{said}");
    }
    assert!(!said.contains("chain/src/Vault.sol:15"), "{said}");
    assert!(!runs.join("2.json").exists());

    // The word of the block is what the switches are read from.
    fs::write(clone.join("chain/Dice.sol"), "block.prevrandao").expect("a contract");
    clone.commit_paths(&["chain"], "a die");
    let head = clone.head();
    case.gh_by(&head, &base, &author);
    let asked = Asked {
        head: head.parse().expect("a commit"),
        ..asked
    };
    asked.kept_on(&shelf);
    let said = link();
    assert!(said.contains("and so do chain/Dice.sol"), "{said}");
    assert!(!said.contains("the guards below ./chain/:"), "{said}");
}

/// A change whose sides get their indexes by a stand-in for solc.
trait Built {
    /// Keeps the index of each side on `shelf`: the one project of the change, with a switch at each guard.
    fn kept_on(&self, shelf: &Shelf) -> Switched;
}

impl Built for Asked<'_> {
    fn kept_on(&self, shelf: &Shelf) -> Switched {
        let home = tempfile::tempdir().expect("a home");
        let compiler = home.path().join(".svm/0.8.33");
        fs::create_dir_all(&compiler).expect("a folder");
        let prints = format!("#!/bin/sh\ncat <<'EOF'\n{TREES}\nEOF\n");
        let solc = compiler.join("solc-0.8.33");
        solc.script(&prints).expect("a program");
        let builds = tempfile::tempdir().expect("a folder");
        let nowhere = Path::new("/nowhere");
        let build = Build {
            clone: self.clone,
            folder: builds.path(),
            program: nowhere,
            clippy: nowhere,
            compiler: Compiler::SERVES,
            toolchain: None,
            typescript: nowhere,
            whose: Whose::Ours,
            opened: Opened::default(),
        };
        let readers = Readers::of(build, home.path());
        for commit in [&self.base, &self.head] {
            let index = readers.index(commit, &System::default());
            shelf.keep(&index.expect("an index"), None).expect("kept");
        }
        let switched = shelf.switched(self, &System::default());
        let mut switched = switched.expect("an answer").expect("both sides are read");
        switched.pop().expect("a project")
    }
}
