//! The store's branch takes co's commits alone: a git run beside co that would move it is refused, with the way to a
//! copy and the manager's way through named.

use std::{
    fs,
    path::Path,
    process::{
        Command,
        Output,
    },
};

use co_core::System;
use co_fixtures::store::{
    Clones,
    GitStore,
    git,
};
use co_store::store::{
    BRANCH,
    Store,
    StoreError,
    Writers,
};

/// A git run as a member runs it in `cwd`, with the repository's hooks, and `repair` in `CO_STORE_REPAIR` where given.
fn member_git(cwd: &Path, args: &[&str], repair: Option<&str>) -> Output {
    let mut git = Command::new("git");
    git.current_dir(cwd)
        .args([
            "-c",
            "user.name=trial",
            "-c",
            "user.email=trial@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env_remove("CO_STORE_REPAIR");
    if let Some(why) = repair {
        git.env("CO_STORE_REPAIR", why);
    }
    git.output().expect("git runs")
}

/// A store that co writes to.
trait WrittenOnce {
    /// One write of co's, which lays the hook.
    fn write_once(&self);
}

impl WrittenOnce for Store {
    fn write_once(&self) {
        self.log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["{}".to_owned()])
        })
        .expect("co's write");
    }
}

/// Breaks: refuse nothing in the hook, and the trial's commit lands; let it run for co's own git too, and co's next
/// write stops.
#[test]
fn a_commit_beside_co_is_refused_and_co_writes_on() {
    let fixture = GitStore::open();
    let store = fixture.store();
    store.write_once();
    let before = fixture.head();
    let refused = member_git(
        fixture.root(),
        &["commit", "-q", "--allow-empty", "-m", "trial"],
        None,
    );
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("co task copy <folder>"), "{said}");
    assert!(said.contains("CO_STORE_REPAIR=<why>"), "{said}");
    assert_eq!(fixture.head(), before);
    store.write_once();
    assert_ne!(fixture.head(), before, "co's own commit passes");
}

/// Break: watch only commits, and a branch moved by `update-ref` or `reset` passes.
#[test]
fn a_branch_moved_by_update_ref_is_refused() {
    let fixture = GitStore::open();
    fixture.store().write_once();
    let head = fixture.head();
    let moved = member_git(
        fixture.root(),
        &["update-ref", "refs/heads/tasks", &fixture.base],
        None,
    );
    assert!(!moved.status.success());
    assert_eq!(fixture.head(), head);
    let other = member_git(
        fixture.root(),
        &["update-ref", "refs/heads/elsewhere", &fixture.base],
        None,
    );
    assert!(other.status.success(), "another branch is no store");
}

/// Break: name no way through, and the manager cannot put the store back.
#[test]
fn the_managers_repair_passes() {
    let fixture = GitStore::open();
    fixture.store().write_once();
    let repair = Some("putting back the records of 04:09");
    let moved = member_git(
        fixture.root(),
        &["update-ref", "refs/heads/tasks", &fixture.base],
        repair,
    );
    assert!(
        moved.status.success(),
        "{}",
        String::from_utf8_lossy(&moved.stderr)
    );
    assert_eq!(fixture.head(), fixture.base);
}

/// Break: lay the hook over whatever stands, and someone else's hook is gone.
#[test]
fn someone_elses_hook_stays() {
    let fixture = GitStore::open();
    let hook = fixture.root().join(".git/hooks/reference-transaction");
    fs::create_dir_all(hook.parent().expect("the hooks")).expect("the hooks' folder");
    fs::write(&hook, "#!/bin/sh\nexit 0\n").expect("someone's hook");
    fixture.store().write_once();
    assert_eq!(
        fs::read_to_string(&hook).expect("the hook"),
        "#!/bin/sh\nexit 0\n"
    );
}

/// Break: lay the hook in `.git/hooks` by name, and a `core.hooksPath` set in the repository's settings skips it.
#[test]
fn the_hook_goes_where_the_repositorys_settings_send_git() {
    let fixture = GitStore::open();
    fixture.git(&["config", "core.hooksPath", ".git/elsewhere"]);
    fixture.store().write_once();
    let refused = member_git(
        fixture.root(),
        &["commit", "-q", "--allow-empty", "-m", "trial"],
        None,
    );
    assert!(
        !refused.status.success(),
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );
    assert!(
        fixture
            .root()
            .join(".git/elsewhere/reference-transaction")
            .is_file()
    );
}

/// Break: lay the hook wherever a relative `core.hooksPath` leads, and the store's next write commits it.
#[test]
fn a_hooks_path_in_a_work_tree_gets_no_hook() {
    let clones = Clones::open();
    let main = clones.clone("main");
    git(&main, &["config", "core.hooksPath", "own-hooks"]);
    let store = clones.store(&main, Writers::Any);
    store.write_once();
    store.write_once();
    let tasks = main.join(".tasks");
    assert!(
        !tasks.join("own-hooks").exists(),
        "a hook in the store's files"
    );
    assert!(
        !main.join("own-hooks").exists(),
        "a hook in the checkout's files"
    );
    assert_eq!(git(&tasks, &["ls-files", "own-hooks"]), "");
}

/// Break: lay the hook wherever an absolute `core.hooksPath` leads, and a folder other repositories share refuses
/// their branches of the store's name.
#[test]
fn a_hooks_path_outside_the_repository_gets_no_hook() {
    let clones = Clones::open();
    let main = clones.clone("main");
    let shared = clones.dir().join("shared-hooks");
    git(
        &main,
        &["config", "core.hooksPath", &shared.display().to_string()],
    );
    clones.store(&main, Writers::Any).write_once();
    assert!(!shared.join("reference-transaction").exists());
}

/// Break: let co write wherever a `.git` leads, and a copy that kept the file commits onto the store's branch.
#[test]
fn co_writes_in_no_copy_whose_git_file_names_the_store() {
    let clones = Clones::open();
    let main = clones.clone("main");
    let store = clones.store(&main, Writers::Any);
    store.write_once();
    let head = git(&main, &["rev-parse", "refs/heads/tasks"]);
    let copy = clones.dir().join("copy");
    let copied = Command::new("cp")
        .arg("-R")
        .arg(main.join(".tasks"))
        .arg(&copy)
        .status()
        .expect("cp runs");
    assert!(copied.success());

    let refused = Store::branch(&copy, Writers::Any, System::default()).log(
        "reminders",
        "reminder",
        |_| Ok::<_, StoreError>(vec!["{}".to_owned()]),
    );

    assert!(
        matches!(refused, Err(StoreError::Borrowed { .. })),
        "{refused:?}"
    );
    assert_eq!(git(&main, &["rev-parse", "refs/heads/tasks"]), head);
}

/// Packing shows the branch's unchanged head to the hook as an update, then the loose file's removal; both pass. Break:
/// refuse every update of the branch, and `git pack-refs` and `git gc` end with 128 in the whole repository.
#[test]
fn packing_the_refs_passes() {
    let fixture = GitStore::open();
    let store = fixture.store();
    store.write_once();

    let packed = member_git(fixture.root(), &["pack-refs", "--all"], None);
    let cleaned = member_git(fixture.root(), &["gc", "-q"], None);

    assert!(
        packed.status.success(),
        "{}",
        String::from_utf8_lossy(&packed.stderr)
    );
    assert!(
        cleaned.status.success(),
        "{}",
        String::from_utf8_lossy(&cleaned.stderr)
    );
    let refused = member_git(
        fixture.root(),
        &["commit", "-q", "--allow-empty", "-m", "trial"],
        None,
    );
    assert!(
        !refused.status.success(),
        "a commit beside co stays refused once the branch is packed"
    );
}

/// Once the branch is packed, deleting it reaches the hook as a removal whose head stands in `packed-refs`, as packing's
/// own removal of the loose file does; only packing names that head as the old one. Break: pass every removal of a
/// packed head, and `git update-ref -d` deletes the store's branch.
#[test]
fn deleting_the_packed_branch_is_refused() {
    let fixture = GitStore::open();
    let store = fixture.store();
    store.write_once();
    let packed = member_git(fixture.root(), &["pack-refs", "--all"], None);
    assert!(
        packed.status.success(),
        "{}",
        String::from_utf8_lossy(&packed.stderr)
    );

    let deleted = member_git(
        fixture.root(),
        &["update-ref", "-d", &format!("refs/heads/{BRANCH}")],
        None,
    );

    assert!(!deleted.status.success(), "the packed branch was deleted");
    let head = member_git(
        fixture.root(),
        &[
            "rev-parse",
            "-q",
            "--verify",
            &format!("refs/heads/{BRANCH}"),
        ],
        None,
    );
    assert!(head.status.success(), "the branch is gone");
}
