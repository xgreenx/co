//! What becomes of the checkouts that cargo made, once no lock file names their commit.

use std::{
    fs::{
        self,
        File,
    },
    os::unix::fs::PermissionsExt as _,
    time::{
        Duration,
        SystemTime,
    },
};

use co_disk::{
    FinishedRules,
    Open,
    Round,
};
use rustix::fs::{
    FlockOperation,
    flock,
};

use crate::Home;

const OF: &str = ".cargo/git/checkouts/engine-1f";
const SETTINGS: &str = r#"[checkouts]
unused = "24h"
folders = [".cargo/git/checkouts/engine-1f"]
pinned_in = ["company"]"#;

/// A lock file that names `commit`.
fn names(commit: &str) -> String {
    let source = format!("git+https://github.com/acme/engine?rev={commit}#{commit}");
    format!("version = 4\n\n[[package]]\nname = \"engine\"\nsource = \"{source}\"\n")
}

impl Home {
    /// A home of cargo's with these checkouts, in which a member's clone names `aaaaaaa` and the company `bbbbbbb`.
    fn with_checkouts(commits: &[&str]) -> Home {
        let home = Home::new();
        home.write(".cargo/git/db/engine-1f/HEAD", "ref: refs/heads/main\n");
        for lock in [".package-cache", ".package-cache-mutate"] {
            home.write(&format!(".cargo/{lock}"), "");
        }
        for commit in commits {
            home.write(&format!("{OF}/{commit}/src/lib.rs"), &"x".repeat(5000));
        }
        let commit = |letter: &str| names(&letter.repeat(40));
        home.write("work/ada/engine/build/co/Cargo.lock", &commit("a"));
        home.write("company/trees/one/Cargo.lock", &commit("b"));
        // What a build wrote names no commit for anybody.
        home.write("company/target/package/Cargo.lock", &commit("c"));
        home
    }

    fn checkouts(&self, open: Option<&[Open]>) -> Round {
        self.ended(SETTINGS, open, false)
    }

    /// The names that stand in the folder of checkouts.
    fn left(&self) -> Vec<String> {
        let left = fs::read_dir(self.path(OF)).expect("the folder");
        let mut left: Vec<String> = left
            .map(|one| {
                let name = one.expect("an entry").file_name();
                name.to_string_lossy().into_owned()
            })
            .collect();
        left.sort();
        left
    }

    /// Asserts that every checkout stays, and why.
    fn all_stay(&self, open: Option<&[Open]>, why: &str) {
        let before = self.left();
        let round = self.checkouts(open);
        assert_eq!(round.ends, []);
        let of = round.stays.iter().find(|stay| stay.name == OF);
        assert_eq!(of.map(|stay| stay.why.as_str()), Some(why), "{round:?}");
        assert_eq!(self.left(), before);
    }
}

/// Breaks: let a commit go that a clone or the company names; or count a lock file that a build wrote.
#[test]
fn a_checkout_goes_once_no_lock_file_names_its_commit() {
    let home = Home::with_checkouts(&["aaaaaaa", "bbbbbbb", "ccccccc", "ddddddd"]);
    let round = home.checkouts(Some(&[]));
    let ends = round.ends.iter().find(|ends| ends.name == OF);
    let ends = ends.unwrap_or_else(|| panic!("{round:?}"));
    assert_eq!(ends.why, "no clone names these checkouts: 2");
    assert!(ends.bytes.is_some_and(|bytes| bytes >= 10_000), "{ends:?}");
    assert_eq!(home.left(), ["aaaaaaa", "bbbbbbb"]);
}

/// Break: read a lock file by its form alone, and a merge conflict in one lets go what both sides name.
#[test]
fn a_lock_file_in_a_conflict_keeps_the_commits_of_both_sides() {
    let home = Home::with_checkouts(&["ccccccc", "ddddddd"]);
    let [ours, theirs] = ["c", "d"].map(|letter| names(&letter.repeat(40)));
    home.write(
        "work/ada/engine/Cargo.lock",
        &format!("<<<<<<< ours\n{ours}=======\n{theirs}>>>>>>> theirs\n"),
    );
    assert_eq!(home.checkouts(Some(&[])).ends, []);
    assert_eq!(home.left(), ["ccccccc", "ddddddd"]);
}

/// Break: give up at a folder that is closed to us, and no checkout ever goes.
#[test]
fn a_closed_folder_holds_no_checkout_back() {
    let home = Home::with_checkouts(&["aaaaaaa", "ccccccc"]);
    home.write("company/closed/Cargo.lock", "");
    let closed = home.path("company/closed");
    let may = |mode| fs::set_permissions(&closed, fs::Permissions::from_mode(mode));
    may(0o000).expect("it closes");
    let round = home.checkouts(Some(&[]));
    may(0o700).expect("it opens");
    assert!(round.ends.iter().any(|ends| ends.name == OF), "{round:?}");
    assert_eq!(home.left(), ["aaaaaaa"]);
}

/// Breaks: take one that somebody has open, or that cargo made a moment ago.
#[test]
fn a_checkout_in_use_or_just_made_stays() {
    let home = Home::with_checkouts(&["ccccccc", "ddddddd", "eeeeeee"]);
    let open = home.opened(8, &format!("{OF}/ccccccc/src/lib.rs"));
    let made = File::open(home.path(OF).join("eeeeeee")).expect("the checkout");
    made.set_modified(SystemTime::now() + Duration::from_secs(2 * 24 * 3600))
        .expect("its time");
    assert_eq!(home.checkouts(Some(&[open])).ends.len(), 1);
    assert_eq!(home.left(), ["ccccccc", "eeeeeee"]);
}

/// Breaks: ask for no lock of cargo's; delete what cargo could not make again; or take an answer that did not come for "nobody".
#[test]
fn checkouts_stay_while_cargo_works_or_nobody_can_tell() {
    for lock in [".package-cache", ".package-cache-mutate"] {
        let home = Home::with_checkouts(&["ccccccc"]);
        let held = File::open(home.path(".cargo").join(lock)).expect("the lock");
        flock(&held, FlockOperation::LockShared).expect("it is free");
        home.all_stay(Some(&[]), "cargo works with it");
    }
    let home = Home::with_checkouts(&["ccccccc"]);
    home.all_stay(None, "we can't tell who uses it: lsof named no open file");
    fs::remove_dir_all(home.path(".cargo/git/db")).expect("it goes");
    home.all_stay(Some(&[]), "cargo could not make them again");
}

/// Break: take any folder for one of cargo's.
#[test]
fn the_settings_name_only_folders_of_checkouts() {
    let refused = |settings: &str| {
        let rules = format!("rests = \"1h\"\ntrial = \"72h\"\nrebuilt = []\n{settings}");
        let refused = toml::from_str::<FinishedRules>(&rules).expect_err("a refusal");
        refused.to_string()
    };
    let other = refused(&SETTINGS.replace("git/checkouts", "registry/src"));
    assert!(other.contains("no `git/checkouts/<name>`"), "{other}");
    let never = refused(&SETTINGS.replace("24h", "0s"));
    assert!(never.contains("above 0"), "{never}");
}
