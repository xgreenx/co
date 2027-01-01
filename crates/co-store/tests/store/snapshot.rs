//! The store as its branch's last commit has it, read from the main checkout: test_scan's `Snapshot` readers, and the
//! plan `co plan` last committed, which `co take`, `co unassign` and the gate rest on.

use std::{
    error::Error,
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    os::unix::fs::symlink,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Body,
    Build,
    Command,
    CommandRunner,
    Config,
    Created,
    Done,
    Event,
    NamesChange as _,
    PrJoined,
    Routing,
    RunError,
    System,
    TakeSaid,
    Taken,
    Whole as _,
};
use co_fixtures::{
    Suite,
    assert_alike,
    github::Repo as _,
    store::{
        Clones,
        git,
    },
    tasks::{
        URL,
        linked,
        pull,
    },
};
use co_store::{
    LastPlanned,
    roster::Session,
    store::{
        Moved,
        Store,
        StoreError,
        Writer,
        Writers,
    },
    task::{
        NoCarry,
        TaskFile,
        Tasks,
    },
};

type Outcome = Result<(), Box<dyn Error>>;

/// A main checkout whose `.tasks` is the `tasks` branch, written by the manager.
struct Branch {
    store: Store,
    root: PathBuf,
    build: Build,
    routing: Routing,
    manager: Session,
    _clones: Clones,
}

/// git, with the commits each search of the history covers written down.
struct Searches(Arc<Mutex<Vec<String>>>);

impl CommandRunner for Searches {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let args = command.argv();
        if let Some(at) = args.iter().position(|arg| arg.starts_with("--grep=")) {
            self.0.lock().whole().push(args[at + 1].clone());
        }
        System::default().run(command)
    }
}

impl Branch {
    fn open() -> Result<Branch, Box<dyn Error>> {
        let clones = Clones::open();
        let main = clones.clone("main");
        let build = Build::compiled();
        Ok(Branch {
            store: clones.store(&main, Writers::Any),
            root: main.join(".tasks"),
            routing: Config::load(&build)?.routing,
            build,
            manager: Session {
                id: "local_manager".into(),
                claude: None,
            },
            _clones: clones,
        })
    }

    /// A new task's id.
    fn create(&self, title: &str) -> Result<String, Box<dyn Error>> {
        let mut writer = Writer {
            session: &self.manager,
            routing: &self.routing,
            carry: &mut NoCarry,
        };
        Ok(self
            .store
            .write(|write| {
                write.create(
                    Created {
                        title: title.to_owned(),
                        repos: vec!["ada/company".into()],
                        differs: None,
                    },
                    "",
                    writer.again(),
                    &self.build,
                )
            })?
            .id)
    }

    /// `text` written as the task's `plan.md` by a write of `kind`: `plan.md` is `co plan`'s.
    fn plan(&self, task_id: &str, text: &str, kind: &str) -> Result<(), StoreError> {
        self.store.write(|write| {
            write.replace(
                task_id,
                TaskFile::Plan,
                |_| Ok::<_, StoreError>(text.to_owned()),
                kind,
            )?;
            Ok(())
        })
    }

    /// The branch's last commit, as a snapshot names it.
    fn place(&self) -> String {
        let head = git(&self.root, &["rev-parse", "HEAD"]);
        format!("tasks at {}", &head[..7])
    }
}

/// test_scan's `Snapshot` readers: the tasks are the branch's last commit, so a line or a folder no write committed
/// has no say.
#[test]
fn a_snapshot_reads_the_tasks_its_branch_last_committed() -> Outcome {
    let branch = Branch::open()?;
    let first = branch.create("first")?;
    let second = branch.create("second")?;
    let log = branch.root.join(&second).join("events.jsonl");
    OpenOptions::new()
        .append(true)
        .open(log)?
        .write_all(b"not an event\n")?;
    fs::create_dir(branch.root.join("T-0099"))?;
    fs::copy(
        branch.root.join(&first).join("events.jsonl"),
        branch.root.join("T-0099/events.jsonl"),
    )?;
    let on_disk = branch.store.tasks()?;
    assert_eq!(on_disk.broken.keys().collect::<Vec<_>>(), [&second]);
    let snapshot = branch.store.snapshot()?;
    let committed = snapshot.tasks()?;
    let ids: Vec<&str> = committed
        .tasks
        .iter()
        .map(|task| task.id.as_str())
        .collect();
    assert_eq!(
        (ids, committed.broken.len()),
        (vec![first.as_str(), second.as_str()], 0)
    );
    assert_eq!(snapshot.place(), branch.place());
    Ok(())
}

/// Break: read each task of the branch for itself, so that none knows of the rows of another.
#[test]
fn a_task_of_the_branch_knows_who_wrote_a_part_of_its_change_by_a_row_of_another()
-> Outcome {
    let branch = Branch::open()?;
    let (first, second) = (branch.create("first")?, branch.create("second")?);
    let taken = Taken {
        role: "developer".to_owned(),
        member: "local_late".to_owned(),
        name: "late".to_owned(),
        row: "Roof".to_owned(),
        repos: vec!["ada/company".to_owned()],
        word: None,
        leaves: None,
        said: TakeSaid::default(),
    };
    let joined = PrJoined {
        url: pull(URL).into(),
        rows: vec!["Roof".to_owned()],
    };
    let paths = [first, second].map(|task| format!("{task}/events.jsonl"));
    for (path, bodies) in paths
        .iter()
        .zip([vec![linked(URL)], vec![Body::from(taken), joined.into()]])
    {
        let mut log = OpenOptions::new()
            .append(true)
            .open(branch.root.join(path))?;
        for body in bodies {
            let event = Event {
                at: "2026-12-15T10:00:00+00:00".parse()?,
                session: "local_late".into(),
                body,
            };
            writeln!(log, "{}", event.to_json()?)?;
        }
    }
    branch
        .root
        .commit_paths(&paths.each_ref().map(String::as_str), "a second row");
    let committed = branch.store.snapshot()?.tasks()?;
    let [first, _] = committed.tasks.as_slice() else {
        return Err("two tasks".into());
    };
    let writers = first.written_elsewhere.get(&pull(URL).name());
    assert!(writers.is_some_and(|writers| writers.contains("local_late")));
    Ok(())
}

/// A log in parts reads whole from the branch too. Break: leave the parts out.
#[test]
fn a_log_in_parts_reads_whole_from_the_branch() -> Outcome {
    let branch = Branch::open()?;
    let task = branch.create("first")?;
    let whole = branch.store.load(&task)?;
    let folder = branch.root.join(&task);
    fs::rename(
        folder.join("events.jsonl"),
        folder.join("events-0001.jsonl"),
    )?;
    fs::write(folder.join("events.jsonl"), "")?;
    let paths =
        ["events.jsonl", "events-0001.jsonl"].map(|name| format!("{task}/{name}"));
    branch
        .root
        .commit_paths(&paths.each_ref().map(String::as_str), "a cut");
    assert_alike!(branch.store.snapshot()?.load(&task)?, whole);
    Ok(())
}

/// A link the branch holds is no file, so its target's log reads as no task; nor is a folder without a log one.
#[test]
fn a_link_or_a_folder_without_a_log_on_the_branch_is_no_task() -> Outcome {
    let branch = Branch::open()?;
    let first = branch.create("first")?;
    fs::create_dir(branch.root.join("T-0099"))?;
    symlink(
        format!("../{first}/events.jsonl"),
        branch.root.join("T-0099/events.jsonl"),
    )?;
    fs::create_dir(branch.root.join("T-0098"))?;
    fs::write(branch.root.join("T-0098/notes.md"), "a note\n")?;
    branch
        .root
        .commit_paths(&["T-0099/events.jsonl", "T-0098/notes.md"], "a link");
    let snapshot = branch.store.snapshot()?;
    assert_eq!(snapshot.folders()?.into_iter().collect::<Vec<_>>(), [first]);
    assert!(!snapshot.listed("T-0099/events.jsonl")?);
    Ok(())
}

/// Files of the branch's commit read at once come as committed, in the order asked, and none for a file it lacks.
///
/// Break: read them from the disk, or leave out one of them.
#[test]
fn files_of_the_commit_read_at_once_come_as_committed() -> Outcome {
    let branch = Branch::open()?;
    let first = branch.create("first")?;
    let note = format!("{first}/notes.md");
    fs::write(branch.root.join(&note), "committed\n")?;
    branch.root.commit_paths(&[&note], "a note");
    fs::write(branch.root.join(&note), "on disk\n")?;
    let snapshot = branch.store.snapshot()?;
    let log = format!("{first}/events.jsonl");
    let paths = [note, format!("{first}/none.md"), log.clone()];
    let read = snapshot.read_many(&paths)?;
    assert_eq!(
        read,
        [Some(b"committed\n".to_vec()), None, snapshot.read(&log)?]
    );
    assert!(read[2].is_some());
    Ok(())
}

/// A checkout with no store and no branch to check out holds no task and no plan.
#[test]
fn a_checkout_without_a_store_holds_no_task() -> Outcome {
    let clones = Clones::open();
    let store = clones.store(&clones.clone("main"), Writers::Any);
    let snapshot = store.snapshot()?;
    assert!(snapshot.tasks()?.tasks.is_empty());
    assert_eq!(snapshot.place(), "tasks, which has no commit");
    assert_eq!(snapshot.planned("T-0001")?, "");
    Ok(())
}

/// test_task's take and unassign: the plan is as `co plan` last committed it; a hand edit committed by another write
/// or left on disk decides nothing.
#[test]
fn the_plan_is_as_co_plan_last_committed_it() -> Outcome {
    let branch = Branch::open()?;
    let task = branch.create("planned")?;
    let other = branch.create("unplanned")?;
    branch.plan(&task, "| row | free |\n", "plan.md")?;
    branch.plan(&task, "| row | mine |\n", "notes")?;
    fs::write(branch.root.join(&task).join("plan.md"), "| row | yours |\n")?;
    let snapshot = branch.store.snapshot()?;
    assert_eq!(snapshot.planned(&task)?, "| row | free |\n");
    assert_eq!(
        snapshot.planned(&other)?,
        branch.store.text(&other, TaskFile::Plan)?
    );
    assert_eq!(snapshot.planned("t-0001")?, "", "no task is spelt so");
    branch.plan(&task, "| row | dev-10 |\n", "plan.md")?;
    assert_eq!(
        snapshot.planned(&task)?,
        "| row | free |\n",
        "a snapshot is the commit it resolved"
    );
    assert_eq!(
        branch.store.snapshot()?.planned(&task)?,
        "| row | dev-10 |\n"
    );
    Ok(())
}

/// A way the store's repository moves.
type Move = fn(&Store) -> Result<Moved, StoreError>;

/// What is committed reads the same wherever the store's commits lie. Break: read the checkout's branch alone, and no
/// decision finds a task once the store has a repository of its own.
#[test]
fn what_is_committed_reads_the_same_from_a_repository_of_the_stores_own() -> Outcome {
    let branch = Branch::open()?;
    let task = branch.create("planned")?;
    branch.plan(&task, "| row | free |\n", "plan.md")?;
    let moves: [Move; 2] = [Store::own_repository, Store::shared_repository];
    for (n, each) in moves.into_iter().enumerate() {
        each(&branch.store)?;
        assert_eq!(branch.store.snapshot()?.load(&task)?.title, "planned");
        let plan = format!("| row | dev-{n} |\n");
        branch.plan(&task, &plan, "plan.md")?;
        assert_eq!(branch.store.snapshot()?.planned(&task)?, plan);
    }
    Ok(())
}

/// Break: take the repository in the store's folder for its record without the checkout's word, and whoever lays one
/// there decides what is committed.
#[test]
fn a_repository_laid_in_the_stores_folder_decides_nothing() -> Outcome {
    let branch = Branch::open()?;
    let task = branch.create("planned")?;
    branch.plan(&task, "| row | free |\n", "plan.md")?;
    fs::rename(branch.root.join(".git"), branch.root.join("aside"))?;
    git(&branch.root, &["init", "-q", "-b", "tasks"]);
    git(
        &branch.root,
        &["commit", "-q", "--allow-empty", "-m", "forged"],
    );

    let read = branch.store.snapshot().map(drop);
    assert!(matches!(read, Err(StoreError::Unnoted { .. })), "{read:?}");
    fs::remove_dir_all(branch.root.join(".git"))?;
    fs::rename(branch.root.join("aside"), branch.root.join(".git"))?;
    assert_eq!(branch.store.snapshot()?.planned(&task)?, "| row | free |\n");
    Ok(())
}

/// A task begins with a plan that `co` wrote, and a write of the daemon's goes over it at once. Breaks: take the
/// template for a hand edit; or a hand edit of it for the template.
#[test]
fn the_plan_that_a_task_begins_with_counts_as_written() -> Outcome {
    let branch = Branch::open()?;
    let task = branch.create("new")?;
    let begun = branch.store.text(&task, TaskFile::Plan)?;
    assert!(begun.contains("| task | owner |"), "{begun}");
    let last = LastPlanned::of(branch.store.reading(), &task)?;
    assert!(last.refusal(&begun).is_none());
    let edited = format!("{begun}| Menu | mine | | | open |\n");
    assert!(last.refusal(&edited).is_some());
    Ok(())
}

/// However many tasks there are, one search of the history finds every plan; the next snapshot's search covers only the
/// commits since. Break: `Plans::at` starts from nothing each time.
#[test]
fn the_plans_of_all_tasks_take_one_search() -> Outcome {
    let branch = Branch::open()?;
    let tasks = [
        branch.create("first")?,
        branch.create("second")?,
        branch.create("third")?,
    ];
    for task in &tasks {
        branch.plan(task, "| row | free |\n", "plan.md")?;
    }
    let searched = Arc::new(Mutex::new(Vec::new()));
    let store =
        Store::branch(&branch.root, Writers::Any, Searches(Arc::clone(&searched)));
    let old = git(&branch.root, &["rev-parse", "HEAD"]).trim().to_owned();
    for snapshot in [store.snapshot()?, store.snapshot()?] {
        for task in &tasks {
            assert_eq!(snapshot.planned(task)?, "| row | free |\n");
        }
    }
    assert_eq!(*searched.lock().whole(), [old.as_str()]);
    branch.plan(&tasks[1], "| row | dev-10 |\n", "plan.md")?;
    let new = git(&branch.root, &["rev-parse", "HEAD"]).trim().to_owned();
    let snapshot = store.snapshot()?;
    let plans = tasks
        .iter()
        .map(|task| snapshot.planned(task))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(
        plans,
        ["| row | free |\n", "| row | dev-10 |\n", "| row | free |\n"]
    );
    assert_eq!(
        *searched.lock().whole(),
        [old.clone(), format!("{old}..{new}")]
    );
    Ok(())
}

/// A branch set back to an older commit keeps no plan of the commits it lost. Break: `Plans::at` goes on from the last
/// commit without asking whether this one follows it.
#[test]
fn a_branch_set_back_has_the_plans_of_its_own_history() -> Outcome {
    let branch = Branch::open()?;
    let task = branch.create("planned")?;
    branch.plan(&task, "| row | free |\n", "plan.md")?;
    let old = git(&branch.root, &["rev-parse", "HEAD"]).trim().to_owned();
    branch.plan(&task, "| row | dev-10 |\n", "plan.md")?;
    assert_eq!(
        branch.store.snapshot()?.planned(&task)?,
        "| row | dev-10 |\n"
    );
    git(&branch.root, &["reset", "-q", "--hard", &old]);
    assert_eq!(branch.store.snapshot()?.planned(&task)?, "| row | free |\n");
    Ok(())
}

/// A take reads the plan under the store lock: a snapshot taken inside a write is the last write's commit.
#[test]
fn a_snapshot_taken_inside_a_write_reads_the_last_write() -> Outcome {
    let branch = Branch::open()?;
    let task = branch.create("planned")?;
    branch.plan(&task, "| row | free |\n", "plan.md")?;
    let read = branch
        .store
        .write(|_| branch.store.snapshot()?.planned(&task))?;
    assert_eq!(read, "| row | free |\n");
    Ok(())
}

/// A plain folder commits nothing: its plan is the file.
#[test]
fn a_plain_folder_plans_its_file() -> Outcome {
    let suite = Suite::open()?;
    let root = suite.root().join("tasks");
    fs::create_dir_all(root.join("T-0001"))?;
    fs::write(root.join("T-0001/plan.md"), "| row | free |\n")?;
    let store = Store::folder(&root);
    assert_eq!(store.snapshot()?.planned("T-0001")?, "| row | free |\n");
    Ok(())
}
