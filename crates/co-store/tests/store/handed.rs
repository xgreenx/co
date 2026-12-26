//! A write as data: decided by a command from what it reads, landed by the daemon where that still stands.

use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    slice,
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicUsize,
            Ordering,
        },
    },
};

use co_core::{
    Assigned,
    Body,
    Build,
    Config,
    Decision,
    Left,
    PrSettled,
    PrState,
    PrTagged,
    Routing,
};
use co_fixtures::tasks::{
    TaskFolder,
    URL,
    pull,
    session,
    verdict_of,
};
use co_store::{
    publish::Spawn,
    steps::StepRow,
    store::{
        By,
        Handed,
        Hands,
        Store,
        StoreError,
        Unhanded,
        Write,
        Writer,
        Wrote,
    },
    task::{
        LoadError,
        NoCarry,
        TaskFile,
        Tasks as _,
    },
};

/// The member that hands in here.
const DEV: By<'static> = By {
    member: "local_dev",
    session: "local_dev",
};

type Meanwhile = Box<dyn Fn(usize) + Send + Sync>;

/// The daemon of a folder: it lands each write for `by`, after what `meanwhile` does at that ask, counted from 1.
struct Daemon {
    store: Store,
    by: By<'static>,
    asked: AtomicUsize,
    meanwhile: Meanwhile,
    answers: Vec<Wrote>,
}

/// The way to a daemon.
struct Door(Arc<Daemon>);

impl Hands for Door {
    fn hand(&self, handed: &Handed) -> Result<Wrote, Unhanded> {
        let Door(daemon) = self;
        (daemon.meanwhile)(daemon.asked.fetch_add(1, Ordering::SeqCst) + 1);
        // As over the socket.
        let line = serde_json::to_string(handed).expect("a line");
        let handed: Handed = serde_json::from_str(&line).expect("the same write");
        let wrote = daemon.store.take_in(&handed, daemon.by).expect("the store");
        Ok(daemon.answers.first().cloned().unwrap_or(wrote))
    }
}

/// A company of one task, which a manager opened and `local_dev` develops, and the stores of its daemon and commands.
struct Company {
    folder: TaskFolder,
    task: String,
}

impl Company {
    fn open() -> Company {
        let folder = TaskFolder::open();
        let manager = session("local_m");
        let task = folder.create("One", &manager).id;
        let assigned = Assigned {
            member: DEV.member.to_owned(),
            role: "developer".to_owned(),
            name: "dev-1".to_owned(),
            repo: None,
            reviews: String::new(),
        };
        folder
            .append(&task, &manager, assigned.into(), None)
            .expect("a member");
        Company { folder, task }
    }

    /// The store of the company, whose `status.md` a publisher leaves.
    fn store(&self) -> Store {
        let log = self.folder.root().with_extension("log");
        Store::folder(self.folder.root())
            .publishing(Spawn::new("/usr/bin/true".into(), log))
    }

    fn daemon(
        &self,
        by: By<'static>,
        meanwhile: impl Fn(usize) + Send + Sync + 'static,
    ) -> Arc<Daemon> {
        Arc::new(Daemon {
            store: self.store(),
            by,
            asked: AtomicUsize::new(0),
            meanwhile: Box::new(meanwhile),
            answers: Vec::new(),
        })
    }

    /// A command's store, whose writes `daemon` lands.
    fn handing(&self, daemon: &Arc<Daemon>) -> Store {
        self.store().handing(Arc::new(Door(Arc::clone(daemon))))
    }

    fn log(&self) -> String {
        self.folder.file(&self.task, "events.jsonl")
    }

    /// How many lines of `kind` the task's log has.
    fn count(&self, kind: &str) -> usize {
        let kind = format!("\"kind\":\"{kind}\"");
        self.log()
            .lines()
            .filter(|line| line.replace(": ", ":").contains(&kind))
            .count()
    }
}

/// Appends `body` to `task` in `write` by `by`.
fn add(
    write: &mut Write<'_>,
    folder: &Routed,
    task: &str,
    by: &str,
    body: Body,
) -> Result<(), LoadError> {
    let session = session(by);
    let writer = Writer {
        session: &session,
        routing: &folder.0,
        carry: &mut NoCarry,
    };
    write.append(task, body, writer, None).map(drop)
}

/// The build's routing.
struct Routed(Routing);

impl Routed {
    fn load() -> Routed {
        let build = Build::compiled();
        Routed(Config::load(&build).expect("the config").routing)
    }
}

fn left(row: &str) -> Body {
    let empty = String::new;
    Left {
        name: empty(),
        row: row.to_owned(),
        waits: Vec::new(),
        branch: None,
        done: empty(),
        left: empty(),
        tried: empty(),
        known: empty(),
        changes: empty(),
        because: None,
        back: None,
        handed_on: BTreeMap::new(),
    }
    .into()
}

/// Break: hand nothing over, or leave a part of it out.
#[test]
fn the_daemon_lands_what_a_command_decided() {
    let company = Company::open();
    let daemon = company.daemon(DEV, |_| {});
    let routed = Routed::load();
    let written = company.handing(&daemon).write(|write| {
        add(write, &routed, &company.task, DEV.member, left("Door"))?;
        write.replace(
            &company.task,
            TaskFile::Plan,
            |plan| Ok::<_, StoreError>(format!("{plan}\nA line.\n")),
            "plan",
        )?;
        Ok::<_, LoadError>("decided")
    });
    assert_eq!(written.expect("a write"), "decided");
    assert_eq!(daemon.asked.load(Ordering::SeqCst), 1);
    assert_eq!(company.count("left"), 1);
    assert!(
        company
            .folder
            .file(&company.task, "plan.md")
            .ends_with("\nA line.\n")
    );
}

/// Break: compare nothing, and the second member's row is written though it was taken meanwhile.
#[test]
fn a_write_whose_ground_moved_is_decided_again() {
    let company = Company::open();
    let (root, task) = (company.folder.root().to_owned(), company.task.clone());
    let daemon = company.daemon(DEV, move |asked| {
        if asked == 1 {
            by_hand(&root, &task, "Door");
        }
    });
    let routed = Routed::load();
    let mut decided = 0;
    let written = company.handing(&daemon).write(|write| {
        decided += 1;
        if write.text(&company.task, TaskFile::Log)?.contains("Door") {
            return Ok::<_, LoadError>("somebody else has it");
        }
        add(write, &routed, &company.task, DEV.member, left("Door"))?;
        Ok("mine")
    });
    assert_eq!(written.expect("a write"), "somebody else has it");
    assert_eq!((decided, company.count("left")), (2, 1));
}

/// Another member's write of `row`, from its own command.
fn by_hand(root: &Path, task: &str, row: &str) {
    let routed = Routed::load();
    Store::folder(root)
        .write(|write| add(write, &routed, task, "local_m", left(row)))
        .expect("another write");
}

/// Break: refuse a write for a file that it only adds to.
#[test]
fn two_writes_that_only_add_to_a_file_do_not_refuse_each_other() {
    let company = Company::open();
    let steps = company
        .folder
        .root()
        .join(&company.task)
        .join("steps.jsonl");
    let line = |by: &str, row: &str| {
        format!(
            "{{\"at\":\"2026-12-17T10:00:00+00:00\",\"session\":\"{by}\",\"row\":\"{row}\",\"kind\":\"written\",\"steps\":[]}}\n"
        )
    };
    let first = line("local_m", "Door");
    let (meanwhile, before) = (steps.clone(), first.clone());
    let daemon = company.daemon(DEV, move |_| {
        fs::write(&meanwhile, &before).expect("a line meanwhile");
    });
    let row: StepRow = serde_json::from_str(&line(DEV.member, "Till")).expect("a row");
    company
        .handing(&daemon)
        .write(|write| write.add_task_rows(&company.task, slice::from_ref(&row), "steps"))
        .expect("a write");
    let text = fs::read_to_string(steps).expect("the steps");
    assert_eq!(daemon.asked.load(Ordering::SeqCst), 1);
    assert!(
        text.starts_with(&first) && text.lines().count() == 2,
        "{text}"
    );
}

/// Break: try for ever, or give the write up.
#[test]
fn a_write_that_keeps_moving_lands_from_the_command() {
    let company = Company::open();
    let (root, task) = (company.folder.root().to_owned(), company.task.clone());
    let daemon = company.daemon(DEV, move |asked| {
        by_hand(&root, &task, &format!("Row{asked}"));
    });
    let routed = Routed::load();
    company
        .handing(&daemon)
        .write(|write| add(write, &routed, &company.task, DEV.member, left("Door")))
        .expect("a write");
    assert_eq!(daemon.asked.load(Ordering::SeqCst), 3);
    assert_eq!(company.count("left"), 4);
}

/// What `take_in` answers a write by `by` of `body` in the name of `writer`, which leaves the log as it was unless it
/// lands.
fn answer(company: &Company, by: By<'static>, writer: &str, body: Body) -> Wrote {
    let taken = Arc::new(Taken::default());
    let routed = Routed::load();
    let before = company.log();
    let _ = company
        .store()
        .handing(Arc::clone(&taken) as Arc<dyn Hands>)
        .write(|write| add(write, &routed, &company.task, writer, body.clone()));
    assert_eq!(company.log(), before, "nothing but the daemon writes here");
    let handed = taken.0.lock().expect("no panic").clone().expect("a write");
    let wrote = company.store().take_in(&handed, by).expect("the store");
    assert_eq!(company.log() != before, wrote == Wrote::Landed, "{wrote:?}");
    wrote
}

/// Keeps the write it is handed.
#[derive(Default)]
struct Taken(Mutex<Option<Handed>>);

impl Hands for Taken {
    fn hand(&self, handed: &Handed) -> Result<Wrote, Unhanded> {
        *self.0.lock().expect("no panic") = Some(handed.clone());
        Ok(Wrote::Landed)
    }
}

/// Breaks: compare no name; let any member write a lead's line; take a kind that the daemon alone writes.
#[test]
fn a_line_is_its_writers_own_and_for_its_role() {
    let company = Company::open();
    let manager = By {
        member: "local_m",
        session: "local_m",
    };
    let stranger = By {
        member: "local_x",
        session: "local_x",
    };
    let verdict: Body = verdict_of("developer", Decision::Approve).into();
    let tagged: Body = PrTagged {
        url: pull(URL),
        importance: "security".to_owned(),
        groups: Vec::new(),
    }
    .into();
    let settled: Body = PrSettled {
        url: pull(URL),
        state: PrState::Merged,
    }
    .into();
    assert!(matches!(
        answer(&company, DEV, "local_m", verdict.clone()),
        Wrote::Refused(why) if why.contains("names local_m")
    ));
    assert!(matches!(
        answer(&company, stranger, "local_x", verdict.clone()),
        Wrote::Refused(_)
    ));
    assert_eq!(answer(&company, DEV, DEV.member, verdict), Wrote::Landed);
    assert!(matches!(
        answer(&company, DEV, DEV.member, tagged.clone()),
        Wrote::Refused(_)
    ));
    assert_eq!(answer(&company, manager, "local_m", tagged), Wrote::Landed);
    assert!(matches!(
        answer(&company, manager, "local_m", settled),
        Wrote::Untaken(_)
    ));
}

/// Breaks: take a path as it is written; follow a link at a folder, or at a file.
#[test]
fn a_write_stays_in_the_tasks_own_files() {
    let company = Company::open();
    let task = &company.task;
    let answer = |path: String, text: &str| {
        let handed = Handed {
            added: vec![(path, text.to_owned())],
            ..Handed::default()
        };
        company.store().take_in(&handed, DEV).expect("the store")
    };
    for path in [
        format!("{task}/../kept.md"),
        "/tmp/kept.md".to_owned(),
        format!("{task}/plan.md\nM 100644 inline kept.md"),
        format!("{task}/.git"),
        "kept.md".to_owned(),
        format!("{task}/deep/er/kept.md"),
        format!("{task}/status.md"),
    ] {
        assert!(
            matches!(answer(path.clone(), "a\n"), Wrote::Untaken(_)),
            "{path}"
        );
    }
    let outside: PathBuf = company.folder.root().with_extension("outside");
    fs::create_dir(&outside).expect("a folder outside");
    fs::write(outside.join("kept.md"), "kept\n").expect("a file outside");
    let own = company.folder.root().join(task);
    symlink(outside.join("kept.md"), own.join("spec.md")).expect("a link at a file");
    symlink(&outside, own.join("answers")).expect("a link at a folder");
    let signed = format!("{{\"session\":\"{}\"}}\n", DEV.member);
    for (path, text) in [("spec.md", "a\n"), ("answers/acme-1.jsonl", &signed)] {
        assert!(
            matches!(answer(format!("{task}/{path}"), text), Wrote::Refused(_)),
            "{path}"
        );
    }
    let names: Vec<_> = fs::read_dir(&outside).expect("the folder").collect();
    assert_eq!(names.len(), 1);
    assert_eq!(
        fs::read_to_string(outside.join("kept.md")).expect("it"),
        "kept\n"
    );
}

/// Break: write it once more from the command.
#[test]
fn a_write_that_may_stand_is_not_written_again() {
    let company = Company::open();
    let daemon = Arc::new(Daemon {
        store: company.store(),
        by: DEV,
        asked: AtomicUsize::new(0),
        meanwhile: Box::new(|_| {}),
        answers: vec![Wrote::MayStand("git is gone".to_owned())],
    });
    let routed = Routed::load();
    let written = company
        .handing(&daemon)
        .write(|write| add(write, &routed, &company.task, DEV.member, left("Door")));
    let error = written.expect_err("nobody knows").to_string();
    assert!(
        error.contains("may stand") && error.contains("git is gone"),
        "{error}"
    );
    assert_eq!(company.count("left"), 1);
}

/// Breaks: leave the task that is opened next out of what a write reads; note a file after it was read.
#[test]
fn a_task_opened_meanwhile_is_seen_by_who_looked_at_all() {
    let company = Company::open();
    let root = company.folder.root().to_owned();
    let daemon = company.daemon(DEV, move |asked| {
        if asked == 1 {
            let line = "{\"v\":1,\"at\":\"2026-12-17T10:00:00+00:00\",\"kind\":\"created\",\"session\":\"local_m\",\"title\":\"Two\",\"repos\":[]}\n";
            fs::create_dir(root.join("T-0002")).expect("a folder");
            fs::write(root.join("T-0002/events.jsonl"), line).expect("a task");
        }
    });
    let routed = Routed::load();
    let mut seen = Vec::new();
    company
        .handing(&daemon)
        .write(|write| {
            seen.push(write.tasks()?.tasks.len());
            add(write, &routed, &company.task, DEV.member, left("Door"))
        })
        .expect("a write");
    assert_eq!(seen, [1, 2]);
}
