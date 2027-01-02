//! What becomes of a member's folder once the work in it is done.

use std::{
    cell::{
        Cell,
        RefCell,
    },
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    os::unix::fs::{
        MetadataExt as _,
        PermissionsExt as _,
        symlink,
    },
    path::Path,
};

use co_core::{
    Clock as _,
    Command,
    CommandRunner,
    Done,
    PrState,
    PullRequestRef,
    RunError,
    System,
    SystemClock,
};
use co_disk::{
    Answers,
    Disk,
    Finished,
    FinishedRules,
    GIVEN_UP,
    Open,
    REASON,
    Round,
    RunLog,
    Users,
    UsersError,
    Work,
};
use co_fixtures::github::{
    Batch,
    FakeGitHub,
};
use jiff::SignedDuration;

use crate::Home;

/// The clone that every test begins with.
const CLONE: &str = "work/ada/engine";
/// A work tree of it, on the branch of a pull request.
const TREE: &str = "work/ada/brakes";
/// How long after its last change a folder counts as left, with and without a pull request.
const LEFT: SignedDuration = SignedDuration::from_hours(2);
const TRIED: SignedDuration = SignedDuration::from_hours(73);

/// A home with a clone of the main branch and a work tree of a pull request, and the GitHub that has both.
struct Shop {
    home: Home,
    github: FakeGitHub,
    work: Work,
    /// What runs open; none where nobody can tell.
    open: Option<Vec<Open>>,
    closed: String,
    stopped: bool,
    asked: BTreeMap<String, u64>,
    /// What the rounds found, as the file of a daemon that starts anew has it.
    answers: RefCell<Vec<u8>>,
    /// The words of each program that the last round started.
    ran: RefCell<Vec<String>>,
    /// What somebody does with git in the clone during the round.
    meanwhile: Option<Meanwhile>,
}

/// What somebody does with git in the clone.
#[derive(Clone, Copy)]
struct Meanwhile {
    /// The command of git after whose first run they do it.
    after: &'static str,
    args: &'static [&'static str],
}

/// The system's processes, beside which somebody works in the clone.
struct Beside<'s> {
    home: &'s Home,
    ran: &'s RefCell<Vec<String>>,
    meanwhile: Cell<Option<Meanwhile>>,
}

impl CommandRunner for Beside<'_> {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let done = System::default().run(command);
        self.ran.borrow_mut().push(format!("{:?}", command.argv()));
        if let Some(meanwhile) = self.meanwhile.get()
            && command.argv().iter().any(|word| word == meanwhile.after)
        {
            self.meanwhile.set(None);
            self.home.git(meanwhile.args);
        }
        done
    }
}

impl Shop {
    /// The one whose pull request stands as `state`.
    fn new(state: PrState) -> Shop {
        let shop = Shop {
            home: Home::new(),
            github: FakeGitHub::default(),
            work: Work::default(),
            open: Some(Vec::new()),
            closed: "-".to_owned(),
            stopped: false,
            asked: BTreeMap::new(),
            answers: RefCell::new(b"{}".to_vec()),
            ran: RefCell::default(),
            meanwhile: None,
        };
        let remote = shop.home.path("github/acme/engine");
        fs::create_dir_all(&remote).expect("a folder");
        shop.home
            .git(&["init", "--quiet", "--bare", &Shop::text(&remote)]);
        shop.home
            .git(&["push", "--quiet", &Shop::text(&remote), "main"]);
        shop.home
            .git(&["worktree", "add", "--quiet", "-b", "brakes", "../brakes"]);
        shop.home
            .write(&format!("{TREE}/brake.rs"), "fn brake() {}\n");
        shop.git(&["add", "brake.rs"]);
        shop.git(&["commit", "--quiet", "-m", "brakes"]);
        shop.git(&[
            "push",
            "--quiet",
            &Shop::text(&remote),
            "HEAD:refs/pull/7/head",
        ]);
        shop.home.build(&format!("{TREE}/target"));
        shop.stands(state)
    }

    fn stands(mut self, state: PrState) -> Shop {
        self.github.states.insert(Shop::pr().to_string(), state);
        self
    }

    fn pr() -> PullRequestRef {
        let link = "https://github.com/acme/engine/pull/7";
        link.parse().expect("a pull request")
    }

    fn text(path: &Path) -> String {
        path.to_str().expect("a path in UTF-8").to_owned()
    }

    /// Git in the work tree.
    fn git(&self, args: &[&str]) {
        let tree = Shop::text(&self.home.path(TREE));
        let words = ["-c", "commit.gpgsign=false", "-C", &tree];
        self.home.git(&[&words, args].concat());
    }

    /// A round so long after the last change of anything, which deletes where it does not only `only_names`.
    fn round(&self, after: SignedDuration, only_names: bool) -> Round {
        let rules: FinishedRules = toml::from_str(&format!(
            "only_names = {only_names}\nrests = \"1h\"\ntrial = \"72h\"\nrebuilt = [\"target\"]"
        ))
        .expect("the settings");
        let disk = Disk {
            rules: &self.home.rules,
            home: self.home.folder.path(),
            runner: &Beside {
                home: &self.home,
                ran: &self.ran,
                meanwhile: Cell::new(self.meanwhile),
            },
            unpressed: None,
        };
        let log = self.log();
        let finished = Finished {
            disk: &disk,
            rules: &rules,
            github: &self.github,
            address: &format!("file://{}", self.home.path("github").display()),
            users: &|| match &self.open {
                Some(open) => Ok(Users {
                    open: open.clone(),
                    ..Users::default()
                }),
                None => Err(UsersError::NoFiles),
            },
            closed: &|path| path.ends_with(&self.closed),
            stopped: &|| self.stopped,
            work: &self.work,
            now: SystemClock.now() + after,
        };
        self.ran.borrow_mut().clear();
        let mut answers: Answers =
            serde_json::from_slice(&self.answers.borrow()).expect("the answers");
        let round = finished
            .round(&self.asked, &mut answers, (!only_names).then_some(&log))
            .expect("a round");
        *self.answers.borrow_mut() = serde_json::to_vec(&answers).expect("their text");
        round
    }

    /// Whether the last round started git with `word`.
    fn asked_git(&self, word: &str) -> bool {
        self.ran.borrow().iter().any(|ran| ran.contains(word))
    }

    fn log(&self) -> RunLog {
        RunLog::at(self.home.path("log"))
    }

    /// What goes in a round so long after the last change.
    fn goes(&self, after: SignedDuration) -> Vec<String> {
        let round = self.round(after, false);
        for gone in &round.ends {
            assert!(!self.home.path(&gone.name).exists(), "{gone:?}");
            assert!(gone.bytes.is_some(), "{gone:?}");
        }
        round.ends.into_iter().map(|gone| gone.name).collect()
    }

    /// Asserts that the folder `name` stays without a question, and why.
    fn stays(&self, name: &str, why: &str) {
        let round = self.round(LEFT, false);
        let stays = round.stays.iter().find(|stay| stay.name == name);
        assert_eq!(stays.map(|stay| stay.why.as_str()), Some(why), "{round:?}");
        assert!(self.home.path(name).exists());
    }

    /// Asserts that the owner of the folder `name` is asked, and what they read of it.
    fn asks(&self, name: &str, unsaved: Option<&str>) {
        let round = self.round(TRIED, false);
        let asks = round.asks.iter().find(|ask| ask.name == name);
        let asks = asks.unwrap_or_else(|| panic!("nobody is asked: {round:?}"));
        assert_eq!(asks.unsaved.as_deref(), unsaved);
        assert_eq!(asks.owner, "ada");
        assert!(self.home.path(name).exists());
    }
}

/// Breaks: wait for a press; count what cargo built as unsaved; or leave the clone's note of a work tree that is gone.
#[test]
fn a_work_tree_goes_once_its_pull_request_ended() {
    for state in [PrState::Merged, PrState::Closed] {
        let shop = Shop::new(state);
        assert_eq!(shop.goes(LEFT), [TREE]);
        assert!(!shop.home.path(CLONE).join(".git/worktrees/brakes").exists());
        assert!(shop.home.path(CLONE).join("target").exists());
        let left = fs::read_dir(shop.home.path("work/ada")).expect("the member's folder");
        assert_eq!(left.count(), 1, "nothing stands aside");
    }
}

/// Break: take a branch for done because GitHub has all of it.
#[test]
fn a_work_tree_of_an_open_pull_request_stays() {
    let round = Shop::new(PrState::Open).round(TRIED, false);
    assert_eq!(round.ends, []);
    assert_eq!(round.asks, []);
}

/// Breaks: delete a clone under its work trees; or let one go that somebody tried a moment ago.
#[test]
fn a_clone_goes_once_no_work_tree_stands_on_it_and_nobody_touched_it_for_long() {
    let shop = Shop::new(PrState::Open);
    shop.home.git(&["checkout", "--quiet", "--detach"]);
    let round = shop.round(TRIED, false);
    let [stays] = round.stays.as_slice() else {
        panic!("{round:?}")
    };
    assert_eq!(stays.name, CLONE);
    assert!(stays.why.ends_with("brakes stands on it"), "{stays:?}");

    let shop = shop.stands(PrState::Merged);
    assert_eq!(shop.goes(LEFT), [TREE]);
    assert_eq!(shop.goes(LEFT), [""; 0]);
    assert_eq!(shop.goes(TRIED), [CLONE]);
}

/// Break: name a folder as gone that is only named.
#[test]
fn a_round_that_only_names_deletes_nothing() {
    let shop = Shop::new(PrState::Merged);
    let round = shop.round(LEFT, true);
    assert!(round.only_names);
    let [ends] = round.ends.as_slice() else {
        panic!("{round:?}")
    };
    assert_eq!((ends.name.as_str(), ends.bytes), (TREE, None));
    assert_eq!(ends.why, format!("{} is {}", Shop::pr(), PrState::Merged));
    assert!(shop.home.path(TREE).join("target/debug/engine").exists());
    assert!(!shop.home.path("log").exists());
}

/// Breaks: leave out any of these uses, and somebody loses the folder they work with.
#[test]
fn a_folder_that_somebody_needs_stays() {
    let mut shop = Shop::new(PrState::Merged);
    shop.work.requests.insert(Shop::pr());
    shop.stays(TREE, &format!("the work of {} goes on", Shop::pr()));

    let mut shop = Shop::new(PrState::Merged);
    let tree = fs::canonicalize(shop.home.path(TREE)).expect("the work tree");
    shop.work.queued.insert(tree);
    shop.stays(TREE, "a run of the queue reads it");

    let mut shop = Shop::new(PrState::Merged);
    shop.work
        .rows
        .push(format!("| A. Measure in ~/{TREE} | ada |"));
    shop.stays(TREE, "an open row names it");

    let shop = Shop::new(PrState::Merged);
    shop.home.git(&["worktree", "lock", "../brakes"]);
    shop.stays(TREE, "its work tree is locked");

    let shop = Shop::new(PrState::Merged);
    shop.home.write(
        &format!("{TREE}/{REASON}"),
        "the numbers are read on Friday\n",
    );
    shop.stays(TREE, "its owner keeps it: the numbers are read on Friday");

    let mut shop = Shop::new(PrState::Merged);
    shop.home.rules.keep = vec![format!("{TREE}/target").into()];
    shop.stays(TREE, "it is marked to be kept");

    let mut shop = Shop::new(PrState::Merged);
    shop.closed = "target/debug".to_owned();
    shop.stays(TREE, "no member may delete all that is in it");

    let mut shop = Shop::new(PrState::Merged);
    shop.open = None;
    shop.stays(TREE, "we can't tell who uses it: lsof named no open file");

    let mut shop = Shop::new(PrState::Merged);
    let tree = fs::canonicalize(shop.home.path(TREE)).expect("the work tree");
    shop.open = Some(vec![Open {
        pid: 7,
        program: "engine".to_owned(),
        path: tree.join("target/debug/engine"),
    }]);
    shop.stays(TREE, "engine is using it (process 7)");

    let mut shop = Shop::new(PrState::Merged);
    shop.stopped = true;
    shop.stays(TREE, "all work is stopped");
}

/// Break: take what the copy's `.git` names for the copy's own.
#[test]
fn the_end_of_a_copy_leaves_the_work_tree_it_was_made_of() {
    let shop = Shop::new(PrState::Open);
    let copy = "work/ada/copy";
    let copies = std::process::Command::new("cp")
        .arg("-R")
        .args([shop.home.path(TREE), shop.home.path(copy)])
        .status();
    assert!(copies.expect("a copy").success());
    shop.home.write(&format!("{copy}/{GIVEN_UP}"), "");
    assert_eq!(shop.goes(LEFT), [copy]);
    shop.git(&["rev-parse", "--verify", "--quiet", "HEAD"]);
}

/// Breaks: ask git for what it tracks alone; or take the borrowing repository's empty index for the work tree's.
#[test]
fn a_folder_with_work_that_nobody_else_has_stays_and_its_owner_is_asked() {
    for (file, unsaved) in [
        ("notes.md", "in no commit: notes.md"),
        ("brake.rs", "in no commit: brake.rs"),
    ] {
        let shop = Shop::new(PrState::Merged);
        shop.home.write(&format!("{TREE}/{file}"), "new");
        shop.asks(TREE, Some(unsaved));
    }

    let shop = Shop::new(PrState::Merged);
    shop.home
        .write(&format!("{CLONE}/.git/info/exclude"), "settings.local\n");
    shop.home.write(&format!("{TREE}/settings.local"), "a key");
    shop.asks(TREE, Some("in no commit: settings.local"));

    let shop = Shop::new(PrState::Merged);
    shop.git(&["rm", "--quiet", "--cached", "brake.rs"]);
    shop.home.write(".gitignore", "");
    shop.asks(TREE, Some("in no commit: brake.rs"));

    let shop = Shop::new(PrState::Merged);
    shop.home
        .write(&format!("{CLONE}/.git/worktrees/brakes/MERGE_HEAD"), "");
    shop.asks(TREE, Some("a step of git waits in it: `MERGE_HEAD`"));
}

/// Break: take a merged pull request for all that its folder has.
#[test]
fn a_commit_that_github_lacks_keeps_its_folder() {
    let shop = Shop::new(PrState::Merged);
    shop.git(&["commit", "--quiet", "--allow-empty", "-m", "one more"]);
    shop.asks(TREE, Some("GitHub lacks commits of `HEAD`"));
}

/// Breaks: ask of the stash of a work tree, which its clone keeps; or forget it with the clone.
#[test]
fn a_stash_keeps_the_clone_and_not_its_work_tree() {
    let shop = Shop::new(PrState::Merged);
    shop.home
        .write(&format!("{TREE}/brake.rs"), "fn stop() {}\n");
    shop.git(&["stash", "--quiet"]);
    assert_eq!(shop.goes(TRIED), [TREE]);
    // The branch of the work tree is in the pull request.
    shop.asks(CLONE, Some("GitHub lacks commits of `refs/stash`"));
}

/// Break: look at the commit that the clone stands on alone.
#[test]
fn a_branch_that_github_lacks_keeps_the_clone() {
    let shop = Shop::new(PrState::Merged);
    assert_eq!(shop.goes(LEFT), [TREE]);
    shop.home.git(&["checkout", "--quiet", "-b", "idea"]);
    shop.home.commit();
    shop.home.git(&["checkout", "--quiet", "main"]);
    shop.asks(CLONE, Some("GitHub lacks commits of `idea`"));
}

/// Break: ask GitHub for each clone by itself, and a round over many takes minutes.
#[test]
fn github_is_asked_once_of_the_commits_that_no_branch_of_its_holds() {
    let shop = Shop::new(PrState::Merged);
    let other = "work/ada/paint";
    shop.git(&["worktree", "add", "--quiet", "-b", "paint", "../paint"]);
    for folder in [TREE, other] {
        let folder = Shop::text(&shop.home.path(folder));
        shop.git(&[
            "-C",
            &folder,
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "more",
        ]);
    }
    let round = shop.round(TRIED, false);
    let asks = round.asks.iter().map(|ask| ask.name.as_str());
    assert_eq!(asks.collect::<BTreeSet<_>>(), [TREE, other].into());
    let called = shop.github.called.lock().expect("one at a time");
    // Once of where they stand, and once of the rest.
    assert_eq!(called["known"].calls, 2);
}

/// Break: read a clone with a part of the history as a whole one, and git fails at its first commit.
#[test]
fn a_clone_with_a_part_of_the_history_goes_like_any_other() {
    let shop = Shop::new(PrState::Merged);
    shop.home.commit();
    let remote = format!("file://{}", shop.home.path("github/acme/engine").display());
    shop.home.git(&["push", "--quiet", &remote, "main"]);
    shop.home.git(&[
        "clone",
        "--quiet",
        "--depth=1",
        "--branch=main",
        &remote,
        "../part",
    ]);
    let part = Shop::text(&shop.home.path("work/ada/part"));
    let origin = "https://github.com/acme/engine";
    shop.home
        .git(&["-C", &part, "remote", "set-url", "origin", origin]);
    let round = shop.round(TRIED, true);
    let ends = round.ends.iter().map(|gone| gone.name.as_str());
    let ends: BTreeSet<&str> = ends.collect();
    assert_eq!(ends, [TREE, "work/ada/part"].into(), "{round:?}");
}

/// Break: go by what a clone held before GitHub was asked, and a branch made meanwhile goes with it.
#[test]
fn a_branch_made_during_the_round_keeps_the_clone() {
    let mut shop = Shop::new(PrState::Merged);
    assert_eq!(shop.goes(LEFT), [TREE]);
    shop.meanwhile = Some(Meanwhile {
        after: "cat-file",
        args: &["branch", "late"],
    });
    assert_eq!(shop.goes(TRIED), [""; 0]);
    shop.meanwhile = None;
    assert_eq!(shop.goes(TRIED), [CLONE]);
}

/// Breaks: delete the objects that another clone reads, one deeper in a folder, a bare one or one beside the members' folders
/// too; or keep a clone for one that goes with it.
#[test]
fn a_clone_from_which_another_borrows_stays() {
    for (borrower, kind) in [
        ("../borrower", "--no-bare"),
        ("../notes/deep/borrower", "--no-bare"),
        ("../borrower.git", "--bare"),
        ("../../manager/review/borrower", "--no-bare"),
    ] {
        let shop = Shop::new(PrState::Merged);
        assert_eq!(shop.goes(LEFT), [TREE]);
        shop.home
            .git(&["clone", "--quiet", "--shared", kind, ".", borrower]);
        let round = shop.round(TRIED, false);
        let stays = round.stays.iter().find(|stay| stay.name == CLONE);
        assert_eq!(
            stays.map(|stay| stay.why.as_str()),
            Some("another clone borrows its objects"),
            "{borrower}: {round:?}"
        );
        assert!(shop.home.path(CLONE).exists());
    }

    let shop = Shop::new(PrState::Merged);
    assert_eq!(shop.goes(LEFT), [TREE]);
    shop.home
        .git(&["clone", "--quiet", "--shared", ".", "target/borrower"]);
    assert_eq!(shop.goes(TRIED), [CLONE]);
}

/// Break: read what clones borrow as the round begins, and never again.
#[test]
fn a_clone_from_which_another_borrows_during_the_round_stays() {
    let mut shop = Shop::new(PrState::Merged);
    assert_eq!(shop.goes(LEFT), [TREE]);
    shop.meanwhile = Some(Meanwhile {
        after: "cat-file",
        args: &["clone", "--quiet", "--shared", ".", "../borrower"],
    });
    let round = shop.round(TRIED, false);
    assert_eq!(round.ends, []);
    assert!(shop.home.path(CLONE).exists());
}

/// Break: go by what clones borrowed before the first work tree went.
#[test]
fn a_clone_from_which_another_borrows_while_its_work_tree_goes_stays() {
    let mut shop = Shop::new(PrState::Merged);
    shop.meanwhile = Some(Meanwhile {
        after: "ls-files",
        args: &["clone", "--quiet", "--shared", ".", "../borrower"],
    });
    assert_eq!(shop.goes(TRIED), [TREE]);
    assert!(shop.home.path(CLONE).exists());
}

/// Break: take a folder in which nobody can look for one without a borrower.
#[test]
fn a_clone_stays_where_a_folder_does_not_read() {
    let shop = Shop::new(PrState::Merged);
    assert_eq!(shop.goes(LEFT), [TREE]);
    shop.home.write("work/ada/notes/shut/run.csv", "1,2");
    let shut = shop.home.path("work/ada/notes/shut");
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).expect("it shuts");
    let round = shop.round(TRIED, false);
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o755)).expect("it opens");
    let stays = round.stays.iter().find(|stay| stay.name == CLONE);
    let stays = stays.unwrap_or_else(|| panic!("{round:?}"));
    assert!(stays.why.contains("which clones borrow"), "{stays:?}");
}

/// Break: read the whole home for a folder of clones that stands at its top.
#[test]
fn a_folder_of_clones_at_the_homes_top_has_nothing_beside_it_read() {
    let mut shop = Shop::new(PrState::Merged);
    shop.home.rules.clones.push("code".into());
    assert_eq!(shop.goes(LEFT), [TREE]);
    shop.home.write("system/run.csv", "1,2");
    let shut = shop.home.path("system");
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).expect("it shuts");
    let round = shop.round(TRIED, false);
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o755)).expect("it opens");
    let ends: Vec<&str> = round.ends.iter().map(|gone| gone.name.as_str()).collect();
    assert_eq!(ends, [CLONE], "{round:?}");

    let mut shop = Shop::new(PrState::Merged);
    shop.home.rules.clones.push("code".into());
    assert_eq!(shop.goes(LEFT), [TREE]);
    shop.home.git(&[
        "clone",
        "--quiet",
        "--shared",
        ".",
        "../../../code/borrower",
    ]);
    assert_eq!(shop.goes(TRIED), [""; 0]);
}

/// Break: look for who borrows below the folder that holds a link alone, and the walk enters none; or ask of the path with
/// its slash at the end, and the system follows the link.
#[test]
fn a_clone_from_which_one_in_a_linked_folder_of_clones_borrows_stays() {
    for clones in ["work/bob", "work/bob/"] {
        let mut shop = Shop::new(PrState::Merged);
        shop.home.rules.clones.push(clones.into());
        assert_eq!(shop.goes(LEFT), [TREE]);
        let borrower = "../../../elsewhere/borrower";
        shop.home
            .git(&["clone", "--quiet", "--shared", ".", borrower]);
        symlink(shop.home.path("elsewhere"), shop.home.path("work/bob")).expect("a link");
        let round = shop.round(TRIED, false);
        let stays = round.stays.iter().find(|stay| stay.name == CLONE);
        assert_eq!(
            stays.map(|stay| stay.why.as_str()),
            Some("another clone borrows its objects"),
            "{clones}: {round:?}"
        );
    }
}

/// Break: ask git in the clone itself, and a program that its settings name runs as whoever looks.
#[test]
fn no_program_that_a_clone_names_is_started() {
    let shop = Shop::new(PrState::Merged);
    let program = shop.home.path("program");
    let ran = shop.home.path("ran");
    shop.home.write(
        "program",
        &format!("#!/bin/sh\ntouch '{}'\ncat\n", ran.display()),
    );
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("a program");
    let program = Shop::text(&program);
    shop.home
        .write(&format!("{CLONE}/.git/info/attributes"), "* filter=own\n");
    for name in ["core.fsmonitor", "filter.own.clean", "filter.own.process"] {
        shop.home.git(&["config", name, &program]);
    }
    fs::remove_file(&ran).unwrap_or_default();
    shop.home
        .write(&format!("{TREE}/brake.rs"), "fn stop() {}\n");
    shop.asks(TREE, Some("in no commit: brake.rs"));
    assert!(!ran.exists());
}

/// Breaks: delete what no repository has without its owner's word; ask of one that somebody still writes to; ask twice; or
/// take another folder of the same name for the one that was asked of.
#[test]
fn a_folder_without_a_repository_goes_by_its_owners_word_alone() {
    let mut shop = Shop::new(PrState::Merged);
    let name = "work/ada/numbers";
    shop.home.write(&format!("{name}/run.csv"), "1,2");
    assert_eq!(shop.round(LEFT, false).asks, []);
    shop.asks(name, None);

    let ino = |shop: &Shop| fs::metadata(shop.home.path(name)).expect("it").ino();
    shop.asked.insert(name.to_owned(), ino(&shop));
    assert_eq!(shop.round(TRIED, false).asks, []);
    fs::rename(shop.home.path(name), shop.home.path("elsewhere")).expect("it moves");
    shop.home.write(&format!("{name}/run.csv"), "3,4");
    shop.asks(name, None);

    shop.home.write(&format!("{name}/{GIVEN_UP}"), "");
    assert_eq!(shop.goes(SignedDuration::ZERO), [name]);
}

/// Break: name the folders by their names, and a message that names a few leaves out those that fill the disk.
#[test]
fn an_owner_is_asked_of_the_biggest_folder_first() {
    let shop = Shop::new(PrState::Open);
    for (name, kilobytes) in [("a", 1), ("b", 90), ("c", 40)] {
        let file = format!("work/ada/{name}/run.csv");
        shop.home.write(&file, &"1,2\n".repeat(kilobytes * 256));
    }
    let asks = shop.round(TRIED, false).asks;
    let names: Vec<&str> = asks.iter().map(|ask| ask.name.as_str()).collect();
    assert_eq!(names, ["work/ada/b", "work/ada/c", "work/ada/a"]);
    assert!(asks[0].bytes >= 90 * 1024);
}

/// Breaks: let the word of an owner take what somebody else needs.
#[test]
fn the_owners_word_takes_no_clone_from_under_its_work_trees() {
    let shop = Shop::new(PrState::Open);
    shop.home.write(&format!("{CLONE}/{GIVEN_UP}"), "");
    assert_eq!(shop.goes(LEFT), [""; 0]);
    shop.home.write(&format!("{TREE}/notes.md"), "a draft");
    shop.home.write(&format!("{TREE}/{GIVEN_UP}"), "");
    assert_eq!(shop.goes(LEFT), [TREE, CLONE]);
}

/// Break: take a file that came with somebody's code for the owner's word, and their work in it is lost.
#[test]
fn a_file_of_the_code_is_not_the_owners_word() {
    let shop = Shop::new(PrState::Open);
    shop.home.write(&format!("{TREE}/{GIVEN_UP}"), "");
    shop.git(&["add", GIVEN_UP]);
    shop.git(&["commit", "--quiet", "-m", "a file"]);
    shop.stays(TREE, "its code has a file `.co-done`");
}

/// Breaks: forget what a round that was cut off moved aside; or delete another folder that came to its place.
#[test]
fn a_round_that_was_cut_off_is_ended_by_the_next() {
    let shop = Shop::new(PrState::Open);
    let aside = shop.home.path("work/ada/.co-disk-goes-old");
    shop.home.write("work/ada/.co-disk-goes-old/file", "x");
    let held = fs::metadata(&aside).expect("the folder");
    let takes = |ino: u64| {
        format!(
            "{{\"takes\":{{\"kind\":\"folders\",\"name\":\"work/ada/old\",\"aside\":\"{}\",\"dev\":{},\"ino\":{ino},\
             \"paths\":[]}}}}\n",
            aside.display(),
            held.dev()
        )
    };
    shop.home.write("log", &takes(held.ino() + 1));
    shop.round(LEFT, false);
    assert!(aside.exists());
    shop.home.write("log", &takes(held.ino()));
    shop.round(LEFT, false);
    assert!(!aside.exists());
}

/// Break: take a time of nothing, by which each folder is long over.
#[test]
fn the_times_are_above_nothing() {
    let rules = |rests: &str| {
        toml::from_str::<FinishedRules>(&format!(
            "rests = \"{rests}\"\ntrial = \"72h\"\nrebuilt = []"
        ))
    };
    assert!(!rules("1h").expect("the settings").only_names);
    let refused = rules("0h").expect_err("no time").to_string();
    assert!(refused.contains("`rests` and `trial` of `[finished]` are times above 0"));
}

/// Breaks: read a work tree's relative path from the daemon's own folder; or take one that its owner locked for gone while its
/// disk is away.
#[test]
fn a_clone_stays_under_a_work_tree_that_does_not_stand_by_its_path() {
    let shop = Shop::new(PrState::Merged);
    assert_eq!(shop.goes(LEFT), [TREE]);
    let tree = "../../../elsewhere/rel";
    shop.home
        .git(&["worktree", "add", "--quiet", "--detach", tree]);
    let note = format!("{CLONE}/.git/worktrees/rel/gitdir");
    shop.home
        .write(&note, "../../../../../../elsewhere/rel/.git\n");
    let stays = || {
        let round = shop.round(TRIED, false);
        let stays = round.stays.iter().find(|stay| stay.name == CLONE);
        let stays = stays.unwrap_or_else(|| panic!("{round:?}"));
        assert!(
            stays.why.ends_with("/elsewhere/rel stands on it")
                && !stays.why.contains(".."),
            "{stays:?}"
        );
    };
    stays();

    let locked = format!("{CLONE}/.git/worktrees/rel/locked");
    shop.home.write(&locked, "");
    let away = shop.home.path("away");
    fs::rename(shop.home.path("elsewhere"), &away).expect("its disk goes");
    stays();
    shop.home
        .write(&note, &format!("{}\n", away.join("gone/.git").display()));
    fs::remove_file(shop.home.path(&locked)).expect("it is unlocked");
    assert_eq!(shop.goes(TRIED), [CLONE]);
}

/// Break: look for a repository inside a checkout only where `.gitmodules` stands.
#[test]
fn a_repository_inside_a_checkout_keeps_it_without_a_file_that_names_it() {
    let shop = Shop::new(PrState::Merged);
    let entry = format!("160000,{},vendor", "7".repeat(40));
    shop.git(&["update-index", "--add", "--cacheinfo", &entry]);
    shop.git(&["commit", "--quiet", "-m", "a vendor"]);
    let remote = Shop::text(&shop.home.path("github/acme/engine"));
    shop.git(&["push", "--quiet", &remote, "HEAD:refs/pull/7/head"]);
    shop.git(&["init", "--quiet", "vendor"]);
    shop.asks(TREE, Some("it holds a repository of its own: `vendor`"));
}

/// Breaks: know a folder by its path from the home on alone; or take a longer name for it.
#[test]
fn a_row_names_a_folder_by_its_owner_and_its_name() {
    for row in [
        "| B. Measure in `ada/brakes`. | ada |",
        "| B. Measure in ada/brakes/src | ada |",
    ] {
        let mut shop = Shop::new(PrState::Merged);
        shop.work.rows.push(row.to_owned());
        shop.stays(TREE, "an open row names it");
    }
    let mut shop = Shop::new(PrState::Merged);
    let others = "| B. Measure in canada/brakes, ada/brakes-2 and brakes | ada |";
    shop.work.rows.push(others.to_owned());
    assert_eq!(shop.goes(LEFT), [TREE]);
}

/// Break: take the folder of a member's forms for one of theirs, and its end takes the reviews that they began.
#[test]
fn nobody_is_asked_of_the_folder_of_forms() {
    let shop = Shop::new(PrState::Open);
    shop.home.write("work/ada/forms/request.json", "{}");
    assert_eq!(shop.round(TRIED, false).asks, []);
    shop.home.write(&format!("work/ada/forms/{GIVEN_UP}"), "");
    assert_eq!(shop.goes(TRIED), [""; 0]);
}

/// Breaks: go by what git compares alone; or ask of a file that is as its commit has it.
#[test]
fn an_edit_that_git_was_told_to_pass_over_is_unsaved() {
    for mark in ["--assume-unchanged", "--skip-worktree"] {
        let shop = Shop::new(PrState::Merged);
        shop.git(&["update-index", mark, "brake.rs"]);
        shop.home
            .write(&format!("{TREE}/brake.rs"), "fn stop() {}\n");
        shop.asks(TREE, Some("in no commit: brake.rs"));
        shop.home
            .write(&format!("{TREE}/brake.rs"), "fn brake() {}\n");
        assert_eq!(shop.goes(LEFT), [TREE], "{mark}");
    }
}

/// Break: look for who needs a folder only where a repository stands at its top, or not in a work tree.
#[test]
fn a_repository_deeper_in_a_folder_keeps_it_for_who_needs_it() {
    let notes = "work/ada/notes";
    for (name, lender, state) in [
        (notes, "../notes/deep/lender", PrState::Open),
        (TREE, "../brakes/target/lender", PrState::Merged),
    ] {
        let borrows = ["clone", "--quiet", "--shared", lender, "../other"];
        let stands = [
            "-C",
            lender,
            "worktree",
            "add",
            "--quiet",
            "--detach",
            "../../../other",
        ];
        for (needs, why) in [
            (&borrows[..], "another clone borrows its objects"),
            (&stands, "work/ada/other stands on it"),
        ] {
            let shop = Shop::new(state);
            shop.home.git(&["clone", "--quiet", ".", lender]);
            shop.home.git(needs);
            if name == notes {
                shop.home.write(&format!("{name}/{GIVEN_UP}"), "");
            }
            let round = shop.round(LEFT, false);
            let stays = round.stays.iter().find(|stay| stay.name == name);
            let stays = stays.unwrap_or_else(|| panic!("{name}: {round:?}"));
            assert!(stays.why.ends_with(why), "{stays:?}");
            fs::remove_dir_all(shop.home.path("work/ada/other")).expect("it goes");
            assert_eq!(shop.goes(LEFT), [name]);
        }
    }
}

/// Break: end the look through a folder at the first thing in it that is newer than the round.
#[test]
fn the_owners_word_during_the_round_takes_nothing_that_is_closed() {
    let mut shop = Shop::new(PrState::Open);
    let name = "work/ada/notes";
    shop.home.write(&format!("{name}/deep/shut/run.csv"), "1,2");
    shop.home.write(&format!("{name}/{GIVEN_UP}"), "");
    shop.closed = "deep/shut".to_owned();
    let round = shop.round(SignedDuration::from_hours(-1), false);
    let stays = round.stays.iter().find(|stay| stay.name == name);
    assert_eq!(
        stays.map(|stay| stay.why.as_str()),
        Some("no member may delete all that is in it"),
        "{round:?}"
    );
    assert!(shop.home.path(name).exists());
}

/// Breaks: forget what a round found of a folder that stays; or go by it once the unsaved file is gone, however deep.
#[test]
fn a_folder_that_stays_as_it_was_is_looked_into_once() {
    let shop = Shop::new(PrState::Merged);
    shop.home.write(&format!("{TREE}/src/deep.rs"), "a");
    shop.git(&["add", "src/deep.rs"]);
    shop.git(&["commit", "--quiet", "-m", "deep"]);
    let remote = Shop::text(&shop.home.path("github/acme/engine"));
    shop.git(&["push", "--quiet", &remote, "HEAD:refs/pull/7/head"]);
    shop.home.write(&format!("{TREE}/src/notes.md"), "new");
    let first = shop.round(LEFT, false);
    assert_eq!(first.asks.len(), 1, "{first:?}");
    assert!(shop.asked_git("status"));

    let second = shop.round(LEFT, false);
    assert_eq!(second.asks, first.asks);
    assert!(!shop.asked_git("status") && !shop.asked_git("cat-file"));

    fs::remove_file(shop.home.path(TREE).join("src/notes.md")).expect("it goes");
    assert_eq!(shop.goes(LEFT), [TREE]);
}

/// Breaks: go by what was found before git wrote to the folder, or before GitHub had its commits.
#[test]
fn a_folder_is_looked_into_again_once_git_or_github_moved() {
    let shop = Shop::new(PrState::Merged);
    shop.git(&["commit", "--quiet", "--allow-empty", "-m", "one more"]);
    let asks = || {
        let round = shop.round(TRIED, false);
        let ask = round.asks.into_iter().find(|ask| ask.name == TREE);
        ask.and_then(|ask| ask.unsaved)
    };
    let lacks = Some("GitHub lacks commits of `HEAD`".to_owned());
    assert_eq!((asks(), asks()), (lacks.clone(), lacks));
    assert!(!shop.asked_git("rev-list"));
    shop.git(&["rm", "--quiet", "--cached", "brake.rs"]);
    assert!(asks().is_some() && shop.asked_git("rev-list"));
    shop.git(&["reset", "--quiet"]);
    assert!(asks().is_some());
    let remote = Shop::text(&shop.home.path("github/acme/engine"));
    shop.git(&["push", "--quiet", &remote, "HEAD:refs/heads/more"]);
    assert_eq!(shop.goes(TRIED), [TREE]);
}

/// Break: take a branch made in a clone for no change of it.
#[test]
fn a_branch_made_between_rounds_has_its_clone_looked_into_again() {
    let shop = Shop::new(PrState::Merged);
    assert_eq!(shop.goes(LEFT), [TREE]);
    shop.home.write(&format!("{CLONE}/notes.md"), "new");
    shop.asks(CLONE, Some("in no commit: notes.md"));
    shop.round(TRIED, false);
    assert!(!shop.asked_git("for-each-ref"));
    shop.home.git(&["branch", "team/late"]);
    shop.round(TRIED, false);
    assert!(shop.asked_git("for-each-ref"));
}

/// Break: go by an answer for ever, and a folder stays whose borrower stopped without a trace at its top.
#[test]
fn an_answer_stands_for_a_day() {
    let shop = Shop::new(PrState::Merged);
    assert_eq!(shop.goes(LEFT), [TREE]);
    shop.home
        .git(&["clone", "--quiet", "--shared", ".", "../borrower"]);
    assert_eq!(shop.goes(TRIED), [""; 0]);
    let alternates = "work/ada/borrower/.git/objects/info/alternates";
    fs::remove_file(shop.home.path(alternates)).expect("it borrows no more");
    let hours = SignedDuration::from_hours;
    let clone = |gone: Vec<String>| gone.iter().any(|name| name == CLONE);
    assert!(!clone(shop.goes(TRIED + hours(23))));
    assert!(clone(shop.goes(TRIED + hours(25))));
}

/// Break: read all the members' folders for who borrows from a folder that stays anyway.
#[test]
fn who_borrows_is_asked_only_of_a_folder_that_would_go() {
    let shop = Shop::new(PrState::Merged);
    shop.home.write(&format!("{TREE}/notes.md"), "new");
    shop.home.write("work/ada/notes/shut/run.csv", "1,2");
    let shut = shop.home.path("work/ada/notes/shut");
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).expect("it shuts");
    let round = shop.round(LEFT, false);
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o755)).expect("it opens");
    let asks = round.asks.iter().find(|ask| ask.name == TREE);
    assert!(asks.is_some(), "{round:?}");
}

/// Breaks: measure a folder without git at each round; or go on so after something came to its top.
#[test]
fn a_folder_without_git_is_measured_again_once_its_top_changed() {
    let shop = Shop::new(PrState::Open);
    let name = "work/ada/numbers";
    shop.home.write(&format!("{name}/deep/run.csv"), "1,2");
    let bytes = || {
        let round = shop.round(TRIED, false);
        let ask = round.asks.iter().find(|ask| ask.name == name);
        ask.expect("its owner is asked").bytes
    };
    let before = bytes();
    let more = "1,2\n".repeat(64 * 256);
    shop.home.write(&format!("{name}/deep/more.csv"), &more);
    assert_eq!(bytes(), before);
    shop.home.write(&format!("{name}/last.csv"), "3,4");
    assert!(bytes() > before);
}

/// Break: forget what the rounds found while GitHub does not answer, and the next one looks into each folder.
#[test]
fn a_round_without_github_forgets_nothing() {
    let shop = Shop::new(PrState::Merged);
    shop.home.write(&format!("{TREE}/notes.md"), "new");
    let first = shop.round(LEFT, false);
    assert_eq!(first.asks.len(), 1, "{first:?}");

    let mut once = shop.github.failing_once.lock().expect("one at a time");
    once.insert(Batch::PrStates);
    drop(once);
    let silent = shop.round(LEFT, false);
    assert_eq!(silent.asks, []);
    let why = silent.stays.iter().find(|stay| stay.name == TREE);
    let why = why.map(|stay| stay.why.as_str()).unwrap_or_default();
    assert!(why.starts_with("GitHub does not say how"), "{silent:?}");

    assert_eq!(shop.round(LEFT, false).asks, first.asks);
    assert!(!shop.asked_git("status"));
}

/// Break: go on asking the owner of a folder whose work began again.
#[test]
fn a_folder_whose_row_opened_again_waits_for_nobody() {
    let mut shop = Shop::new(PrState::Merged);
    shop.home.write(&format!("{TREE}/notes.md"), "new");
    assert_eq!(shop.round(LEFT, false).asks.len(), 1);
    shop.work.requests.insert(Shop::pr());
    shop.stays(TREE, &format!("the work of {} goes on", Shop::pr()));
}
