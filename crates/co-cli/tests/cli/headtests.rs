//! Whether the tests of a request passed that GitHub runs no check of, as the daemon reads it.

use std::{
    fs,
    path::Path,
};

use co_cli::cmd::daemon::headtests::HeadRuns;
use co_core::{
    Build,
    Home,
    Sha,
};
use co_fixtures::store::git;
use co_github::{
    Copies,
    FetchLogin,
    Mirrors,
    Source,
};
use co_review::tested::{
    TellsTested as _,
    Tested,
    UncheckedHead,
};
use co_store::settings::SettingsSet;
use tempfile::TempDir;

/// The repository of the request.
const REPO: &str = "ada/shop";
/// What the main branch asks of every project.
const EVERY: &str = "\n[[gate.merge.tested]]\nrepo = \"*\"\n";

/// The company's main checkout, and the repository of a request beside it.
struct World {
    folder: TempDir,
    set: SettingsSet,
    copies: Copies,
}

impl World {
    fn open() -> World {
        let folder = tempfile::tempdir().expect("a folder");
        let (main, shop) = (
            folder.path().join("main"),
            folder.path().join("origin/ada/shop.git"),
        );
        let compiled = Build::compiled();
        World::repository(&main);
        fs::create_dir_all(main.join("build")).expect("a folder");
        for name in ["approvals.toml", "routing.toml"] {
            let text = compiled.text(name).expect("the sample's");
            let own = text.split_inclusive("\n\n");
            let own: String = own
                .filter(|table| !table.contains("[[gate.merge.tested]]"))
                .collect();
            let rows = if name == "approvals.toml" { EVERY } else { "" };
            fs::write(main.join("build").join(name), own + rows).expect("a file");
        }
        World::commit(&main);
        git(&main, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        World::repository(&shop);
        World::commit(&shop);
        let copies = Copies::of(Mirrors {
            folder: folder.path().join("copies"),
            source: Source {
                address: format!("file://{}/", folder.path().join("origin").display()),
                protocol: "file",
                login: FetchLogin::Nobody,
                checkouts: Default::default(),
            },
            forks: Default::default(),
        });
        World {
            set: SettingsSet::of(&compiled).expect("the settings"),
            folder,
            copies,
        }
    }

    fn repository(folder: &Path) {
        fs::create_dir_all(folder).expect("a folder");
        git(folder, &["init", "-q", "-b", "main"]);
    }

    /// All that `folder` holds, as a commit.
    fn commit(folder: &Path) -> Sha {
        git(folder, &["add", "-A"]);
        git(folder, &["commit", "-q", "--allow-empty", "-m", "a change"]);
        let head = git(folder, &["rev-parse", "HEAD"]);
        head.trim().parse().expect("a commit")
    }

    fn tested(&self, head: &UncheckedHead) -> Tested {
        let runs = HeadRuns {
            set: &self.set,
            main: &self.folder.path().join("main"),
            home: &Home::at(self.folder.path()),
            copies: &self.copies,
        };
        runs.tested(head)
    }
}

/// Breaks: take an edit in the main checkout for the company's word; read another commit than the request's last; or call
/// a commit tested that nobody can read.
#[test]
fn a_head_owes_the_runs_that_the_main_branch_asks_for() {
    let world = World::open();
    let (main, shop) = (
        world.folder.path().join("main"),
        world.folder.path().join("origin/ada/shop.git"),
    );
    let base: Sha = git(&shop, &["rev-parse", "HEAD"])
        .trim()
        .parse()
        .expect("a commit");
    fs::write(shop.join("foundry.toml"), "").expect("a file");
    let sha = World::commit(&shop);
    let head = UncheckedHead {
        pr: format!("https://github.com/{REPO}/pull/1")
            .parse()
            .expect("a request"),
        sha,
        base,
        fork: false,
        task: Some("T-0001".to_owned()),
    };
    let gate = main.join("build/approvals.toml");
    let text = fs::read_to_string(&gate).expect("the gate");
    fs::write(&gate, text.replace(EVERY, "")).expect("an edit");
    let Tested::Owed(why) = world.tested(&head) else {
        panic!("no run ended on its files")
    };
    assert!(why.contains("ask for a run of `forge test`"), "{why}");
    assert!(why.contains("`co run add --task T-0001 "), "{why}");

    let gone = UncheckedHead {
        sha: "c".repeat(40).parse().expect("a commit"),
        ..head
    };
    let Tested::Owed(why) = world.tested(&gone) else {
        panic!("nobody can read it")
    };
    assert!(
        why.contains("whether its tests passed is not known"),
        "{why}"
    );
}
