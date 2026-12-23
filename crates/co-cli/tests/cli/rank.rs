//! `co task rank`, `co task repos`, `co task new` and `co task show` as `co` takes them on its command line: what each
//! writes and prints, and who may run it.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::process::Command;

use co_core::daemon::Request;
use co_fixtures::tasks::{REPO, TaskFolder, session};
use co_messages::queue::Item;
use co_store::rank::{Kind, Ranks};
use co_store::roster::{Change, FOLDER};
use co_store::store::StoreError;
use co_store::task::Tasks;
use serde::de::IgnoredAny;
use tempfile::TempDir;

use crate::stand_in::{Answer, StandIn};

/// A second repo the staffed task does not hold.
const SECOND: &str = "acme/infra";

/// What one `co` run ended in.
struct Ran {
    code: Option<i32>,
    out: String,
    err: String,
}

/// co-fixtures' staffed task, whose developer manages nothing, five tasks `a` to `e` its manager opened, and a home
/// short enough for the daemon's socket under it.
struct Case {
    folder: TaskFolder,
    home: TempDir,
    staffed: String,
    ids: BTreeMap<char, String>,
}

impl Case {
    fn new() -> Case {
        let folder = TaskFolder::open();
        let staffed = folder.staffed().id;
        let manager = session("local_manager");
        let ids = "abcde"
            .chars()
            .map(|name| (name, folder.create(&name.to_string(), &manager).id))
            .collect();
        let home = tempfile::Builder::new()
            .prefix("co")
            .tempdir_in("/tmp")
            .expect("a short home");
        let case = Case {
            folder,
            home,
            staffed,
            ids,
        };
        case.daemon();
        case
    }

    /// A daemon at the store's socket that names an empty queue to every caller, for as long as the test runs.
    fn daemon(&self) {
        let stand_in = StandIn {
            home: self.home.path(),
            tasks: self.folder.root(),
        };
        stand_in.serve(|_: Request<IgnoredAny>| Answer::of(&Vec::<Item>::new()));
    }

    /// The ids of the tasks `names` names, first to last.
    fn ids(&self, names: &str) -> Vec<String> {
        names.chars().map(|name| self.ids[&name].clone()).collect()
    }

    /// `co task rank <kind> <ids>` run by the member `local_<key>`.
    fn rank(&self, key: &str, kind: &str, ids: &[String]) -> Ran {
        self.co(key, &["task", "rank", kind], ids)
    }

    /// `co task repos <staffed task> <action> <repos>` run by the member `local_<key>`.
    fn repos(&self, key: &str, action: &str, repos: &[&str]) -> Ran {
        self.co(key, &["task", "repos", self.staffed.as_str(), action], repos)
    }

    /// How many tasks the store holds.
    fn count(&self) -> usize {
        self.folder.store().tasks().expect("the tasks").tasks.len()
    }

    /// `co <command> <args>` run by the member `local_<key>`.
    fn co<S: AsRef<OsStr>>(&self, key: &str, command: &[&str], args: &[S]) -> Ran {
        let done = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(command)
            .args(args)
            .env_clear()
            .env("HOME", self.home.path())
            .env("CO_STORE", self.folder.root())
            .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{key}"))
            .env("CLAUDE_CODE_SESSION_ID", format!("claude-{key}"))
            .output()
            .expect("co runs");
        Ran {
            code: done.status.code(),
            out: String::from_utf8_lossy(&done.stdout).into_owned(),
            err: String::from_utf8_lossy(&done.stderr).into_owned(),
        }
    }

    /// `session` hired onto the staff as the developer `name`, in the place of whoever had the name.
    fn hire(&self, session: &str, name: &str) {
        let hired = Change::Hired {
            at: "2026-12-17T10:00:00+00:00".parse().expect("a moment"),
            session: session.to_owned(),
            name: name.to_owned(),
            role: "developer".to_owned(),
            harness: "claude".to_owned(),
        };
        let line = hired.line().expect("a roster line");
        self.folder
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line]))
            .expect("hired");
    }

    /// The staffed task's repos as the store folds them now.
    fn held(&self) -> Vec<String> {
        self.folder.store().load(&self.staffed).expect("the task").repos
    }

    /// The orders the store's ranks log holds now.
    fn ranks(&self) -> Ranks {
        Ranks::of(self.folder.store()).expect("the ranks log")
    }
}

/// test_rank.py's orders, written through the command line: each order reads back from the ranks log as written,
/// and each run prints every ranked open task first to last with its rank, tooling at 2. Break: print the ranks in
/// id order, or write the kind's order without its tasks, and this fails.
#[test]
fn the_manager_writes_each_order_and_reads_the_ranks_after_it() {
    let case = Case::new();
    let [a, b, c, d, e] = ["a", "b", "c", "d", "e"].map(|name| case.ids(name).remove(0));

    let features = case.rank("manager", "feature", &case.ids("abc"));
    assert_eq!(
        (features.code, features.err.as_str()),
        (Some(0), ""),
        "{}",
        features.err
    );
    assert_eq!(features.out, format!("1      {a}\n3      {b}\n4      {c}\n"));
    let tooling = case.rank("manager", "tooling", &case.ids("ed"));
    assert_eq!(tooling.code, Some(0), "{}", tooling.err);
    assert_eq!(
        tooling.out,
        format!("1      {a}\n2.1    {e}\n2.2    {d}\n3      {b}\n4      {c}\n")
    );

    let ranks = case.ranks();
    assert_eq!(ranks.order(Kind::Feature), case.ids("abc"));
    assert_eq!(ranks.order(Kind::Tooling), case.ids("ed"));
}

/// test_only_the_manager_ranks. Break: drop the manager check, and the developer's order is written.
#[test]
fn only_the_manager_ranks() {
    let case = Case::new();

    let refused = case.rank("developer", "feature", &case.ids("a"));

    assert_eq!(
        (refused.code, refused.err.as_str(), refused.out.as_str()),
        (Some(1), "co: the order of tasks belongs to the manager\n", "")
    );
    assert_eq!(case.ranks(), Ranks::default());
}

/// test_task.py's repos add and remove, through the command line: each run prints the task's repos after it, and the
/// store folds the same. Break: print the repos the command named, and the add's line lacks the intake repo.
#[test]
fn the_manager_adds_a_repo_and_takes_it_off() {
    let case = Case::new();

    let added = case.repos("manager", "add", &[SECOND]);
    assert_eq!((added.code, added.err.as_str()), (Some(0), ""), "{}", added.err);
    assert_eq!(added.out, format!("{} repos: {REPO}, {SECOND}\n", case.staffed));
    assert_eq!(case.held(), [REPO, SECOND]);

    let removed = case.repos("manager", "remove", &[SECOND]);
    assert_eq!((removed.code, removed.err.as_str()), (Some(0), ""), "{}", removed.err);
    assert_eq!(removed.out, format!("{} repos: {REPO}\n", case.staffed));
    assert_eq!(case.held(), [REPO]);
}

/// A task with no repo is refused before co runs. Break: drop `required` from `--repo`, and the run reaches the pin
/// check.
#[test]
fn a_task_with_no_repo_opens_none() {
    let case = Case::new();
    let before = case.count();

    let repoless = case.co(
        "manager",
        &["task", "new", "Postcards", "--pin", &"0".repeat(40)],
        &[] as &[&str],
    );

    assert_eq!(repoless.code, Some(2));
    assert_eq!(case.count(), before);
}

/// The build's `notes.toml` holds T-0008 as a task whose texts stay with its members. Break: show it to any caller,
/// or to a member another session replaced on the staff.
#[test]
fn a_task_that_stays_with_its_members_shows_to_them_alone() {
    let case = Case::new();
    let manager = session("local_manager");
    let mut last = String::new();
    while last != "T-0008" {
        last = case.folder.create("Sealed", &manager).id;
    }

    let refused = case.co("developer", &["task", "show"], &["T-0008"]);
    assert_eq!(
        (refused.code, refused.err.as_str(), refused.out.as_str()),
        (Some(1), "co: co task show: T-0008 stays with its members\n", "")
    );
    let shown = case.co("manager", &["task", "show"], &["T-0008"]);
    assert_eq!(shown.code, Some(0), "{}", shown.err);
    assert!(shown.out.starts_with("T-0008  intake  Sealed\n"), "{}", shown.out);

    case.hire("local_manager", "boss");
    case.hire("local_heir", "boss");
    let left = case.co("manager", &["task", "show"], &["T-0008"]);
    assert_eq!(
        (left.code, left.err, left.out),
        (refused.code, refused.err, refused.out)
    );
}
