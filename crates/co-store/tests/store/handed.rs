//! A write that a command decides without the lock and hands over: it lands as one of the applier's own, is decided anew
//! where what it was decided from moved, and changes no file that a command does not write.

use std::{
    collections::VecDeque,
    convert::Infallible,
    fs,
    os::unix::fs::symlink,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Blocker,
    Body,
    ChangeId,
    ChangeName,
    Created,
    NamesChange as _,
    PrJoined,
    TakeSaid,
    Taken,
};
use co_fixtures::{
    orders::Orders as _,
    store::GitStore,
    tasks::{
        AT,
        REPO,
        TaskFolder,
        URL,
        blocker,
        pull,
        session,
    },
};
use co_store::{
    log::LogRow,
    order::Change,
    steps::StepRow,
    store::{
        Hand,
        Handed,
        NotOurs,
        Store,
        StoreError,
        Way,
        Write,
        Writer,
    },
    task::{
        LoadError,
        NoCarry,
        Task,
        TaskFile,
        Tasks,
    },
};

type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;
/// Reads of the task named and counts what it read.
type Read = fn(&dyn Tasks, &str) -> usize;
/// What another writer does just before a write arrives.
type Meanwhile = Box<dyn FnOnce(&Store) + Send>;

/// The one who applies the writes, over a store of its own at the same folder.
#[derive(Clone)]
struct Applier(Arc<Inner>);

struct Inner {
    store: Store,
    meanwhile: Mutex<VecDeque<Meanwhile>>,
    /// What it made of each write.
    made: Mutex<Vec<Hand>>,
}

impl Applier {
    fn of(store: Store, meanwhile: impl IntoIterator<Item = Meanwhile>) -> Applier {
        Applier(Arc::new(Inner {
            store,
            meanwhile: Mutex::new(meanwhile.into_iter().collect()),
            made: Mutex::default(),
        }))
    }

    fn made(&self) -> Vec<Hand> {
        self.0.made.lock().expect("the list").clone()
    }
}

impl Way for Applier {
    fn hand(&self, handed: &Handed) -> Result<Hand, StoreError> {
        let next = self.0.meanwhile.lock().expect("the list").pop_front();
        if let Some(meanwhile) = next {
            meanwhile(&self.0.store);
        }
        // As over the socket.
        let line = serde_json::to_string(handed).expect("a line");
        let handed: Handed = serde_json::from_str(&line).expect("the same write");
        let made = self.0.store.take(&handed, |_| Ok::<_, Wrong>(()));
        let made = made.map_err(|why| StoreError::NotTaken(why.to_string()))?;
        self.0.made.lock().expect("the list").push(made.clone());
        Ok(made)
    }
}

/// Why a write was not applied.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Wrong {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Shape(#[from] NotOurs),
    #[error("not yours")]
    Refused,
}

/// A line of a log outside every task.
#[derive(serde::Serialize)]
pub(crate) struct Line {
    pub(crate) text: &'static str,
}

impl LogRow for Line {
    const FOLDER: &'static str = "gripes";
}

fn body(id: &str) -> Body {
    let blocker: Blocker = blocker(id, "a wait");
    blocker.into()
}

trait Blocks {
    /// Appends a blocker to `task`, whatever it holds.
    fn block(&self, folder: &TaskFolder, task: &str, id: &str) -> Outcome;
}

impl Blocks for Store {
    fn block(&self, folder: &TaskFolder, task: &str, id: &str) -> Outcome {
        let writer = Writer {
            session: &session("local_a"),
            routing: folder.routing(),
            carry: &mut NoCarry,
        };
        self.append(task, |_| Ok::<_, LoadError>(body(id)), writer, None)?;
        Ok(())
    }
}

/// Break: apply the lines without the commit's subject, or by a commit for each file.
#[test]
fn a_write_that_is_handed_over_lands_in_one_commit_of_the_applier() -> Outcome {
    let git = GitStore::open();
    let applier = Applier::of(git.store(), []);
    let store = git.store().handing(applier.clone());
    let before = git.subjects().len();
    store.write(|write| {
        write.add_rows(&[Line { text: "one" }, Line { text: "two" }], "said")
    })?;
    assert_eq!(applier.made(), [Hand::Kept]);
    assert_eq!(git.subjects().len(), before + 1);
    assert_eq!(
        git.committed("gripes/events.jsonl"),
        "{\"text\": \"one\"}\n{\"text\": \"two\"}\n"
    );
    assert_eq!(git.status(), "");
    Ok(())
}

/// Breaks: note no file that the store's index, its kept plan, steps or orders answer for; or look at the files before the
/// lock.
#[test]
fn a_write_is_decided_anew_where_a_file_it_read_moved() -> Outcome {
    let folder = Arc::new(TaskFolder::open());
    let task = folder.create("a task", &session("local_a")).id;
    let reads: [(&str, Read); 6] = [
        ("load", |write, task| {
            write.load(task).map_or(0, |task| task.events.len())
        }),
        ("shared", |write, task| {
            write.shared(task).map_or(0, |task| task.events.len())
        }),
        ("tasks", |write, _| {
            let tasks = write.tasks().expect("the tasks");
            tasks.iter().map(|task| task.events.len()).sum()
        }),
        ("plan", |write, task| {
            write.plan(task).map_or(0, |plan| plan.rows().len())
        }),
        ("steps", |write, task| {
            let steps = write.steps(task).expect("the steps");
            usize::from(steps.of_row("Menu").is_some())
        }),
        ("orders", |write, _| {
            let orders = write.orders().expect("the orders");
            usize::from(format!("{orders:?}").contains("Menu"))
        }),
    ];
    for (number, (name, read)) in reads.into_iter().enumerate() {
        let (other, moved) = (Arc::clone(&folder), task.clone());
        let applier = Applier::of(
            Store::folder(folder.root()),
            [Box::new(move |store: &Store| match name {
                "plan" => {
                    let plan = "| a row |\n";
                    let write = |write: &mut Write<'_>| {
                        write.replace(
                            &moved,
                            TaskFile::Plan,
                            |_| Ok::<_, StoreError>(plan.to_owned()),
                            "plan",
                        )
                    };
                    store.write(write).expect("another plan");
                }
                "steps" => {
                    let list = Vec::from(["draw it".parse().expect("a step")]);
                    let list = list.try_into().expect("steps");
                    let at = AT.parse().expect("a moment");
                    let line = [StepRow::written(at, "local_b", "Menu", list)];
                    store
                        .write(|write| write.add_task_rows(&moved, &line, "steps"))
                        .expect("other steps");
                }
                "orders" => store.order_rows(&moved, &["Menu"]),
                _ => store
                    .block(&other, &moved, &format!("b-{number}"))
                    .expect("another event"),
            }) as Meanwhile],
        );
        let store = Store::folder(folder.root()).handing(applier.clone());
        // A store that runs on keeps what it read: the write goes by that.
        read(&store, &task);
        let mut seen = Vec::new();
        store.write(|write| {
            seen.push(read(write, &task));
            write.add_rows(&[Line { text: "decided" }], "said")
        })?;
        let stale = Hand::Moved(match name {
            "plan" => format!("{task}/plan.md"),
            "steps" => format!("{task}/steps.jsonl"),
            "orders" => Change::path(),
            _ => format!("{task}/events.jsonl"),
        });
        assert_eq!(applier.made(), [stale, Hand::Kept], "{name}");
        assert_eq!(seen.len(), 2, "{name}");
        assert!(name == "plan" || seen[1] == seen[0] + 1, "{name}: {seen:?}");
    }
    let lines = folder.store().read_log("gripes")?;
    assert_eq!(lines.lines().count(), 6, "each decision landed once");
    Ok(())
}

/// Break: count the read before an append, or the look whether the task is there, as one that the write goes by.
#[test]
fn a_write_that_only_appends_goes_through_beside_others_to_the_same_file() -> Outcome {
    let folder = TaskFolder::open();
    let applier = Applier::of(
        Store::folder(folder.root()),
        [Box::new(|store: &Store| {
            store
                .write(|write| write.add_rows(&[Line { text: "theirs" }], "said"))
                .expect("another line");
        }) as Meanwhile],
    );
    let store = Store::folder(folder.root()).handing(applier.clone());
    store.write(|write| write.add_rows(&[Line { text: "ours" }], "said"))?;
    assert_eq!(applier.made(), [Hand::Kept]);
    assert_eq!(
        folder.store().read_log("gripes")?,
        "{\"text\": \"theirs\"}\n{\"text\": \"ours\"}\n"
    );
    Ok(())
}

/// Break: number a new task by a list of tasks that nobody looks at again.
#[test]
fn two_new_tasks_never_get_one_number() -> Outcome {
    let folder = Arc::new(TaskFolder::open());
    let other = Arc::clone(&folder);
    let applier = Applier::of(
        Store::folder(folder.root()),
        [Box::new(move |_: &Store| {
            other.create("theirs", &session("local_b"));
        }) as Meanwhile],
    );
    let store = Store::folder(folder.root()).handing(applier);
    let by = session("local_a");
    let mut writer = Writer {
        session: &by,
        routing: folder.routing(),
        carry: &mut NoCarry,
    };
    let task = store.write(|write| {
        write.create(
            Created {
                title: "ours".into(),
                repos: vec![],
                differs: None,
            },
            "",
            writer.again(),
            folder.build(),
        )
    })?;
    assert_eq!(task.id, "T-0002");
    assert_eq!(folder.store().load("T-0001")?.title, "theirs");
    assert_eq!(folder.store().load("T-0002")?.title, "ours");
    Ok(())
}

/// Break: tell the other tasks of who wrote a part of their change only once the write that joins it has ended.
#[test]
fn a_write_that_joins_a_row_tells_the_other_task_who_wrote_it() -> Outcome {
    let folder = TaskFolder::open();
    folder.staffed();
    let by = session("local_late");
    let mut writer = Writer {
        session: &by,
        routing: folder.routing(),
        carry: &mut NoCarry,
    };
    let taken = Taken {
        role: "developer".to_owned(),
        member: "local_late".to_owned(),
        name: "late".to_owned(),
        row: "Roof".to_owned(),
        repos: vec![REPO.to_owned()],
        word: None,
        goes_on: false,
        leaves: None,
        said: TakeSaid::default(),
    };
    let joined = PrJoined {
        url: pull(URL).into(),
        rows: vec!["Roof".to_owned()],
    };
    let listing = folder.store().write(|write| {
        let created = Created {
            title: "another".into(),
            repos: vec![REPO.to_owned()],
            differs: None,
        };
        let task = write.create(created, "", writer.again(), folder.build())?;
        for body in [Body::from(taken.clone()), joined.clone().into()] {
            write.append(&task.id, body, writer.again(), None)?;
        }
        Ok::<_, LoadError>(write.tasks()?)
    })?;
    let first = listing.tasks.first().ok_or("a first task")?;
    let writers = first.written_elsewhere.get(&pull(URL).name());
    assert!(writers.is_some_and(|writers| writers.contains("local_late")));
    Ok(())
}

/// Breaks: hand over a decision that refuses, or a write that changes nothing.
#[test]
fn a_refusal_and_an_empty_write_are_handed_to_nobody() -> Outcome {
    let folder = TaskFolder::open();
    let applier = Applier::of(Store::folder(folder.root()), []);
    let store = Store::folder(folder.root()).handing(applier.clone());
    let refused = store.write(|write| {
        write.add_rows(&[Line { text: "no" }], "said")?;
        Err::<Infallible, _>(StoreError::NotTaken("mine".to_owned()))
    });
    assert!(refused.is_err());
    assert_eq!(store.write(|_| Ok::<_, StoreError>(7))?, 7);
    assert_eq!(applier.made(), []);
    assert_eq!(folder.store().read_log("gripes")?, "");
    Ok(())
}

/// A write lands its log before its plan, so a decision beside it may find the plan new and the log old. Breaks: let a
/// refusal stand that was decided so; or decide a refusal anew that no write was beside.
#[test]
fn a_refusal_from_half_a_write_is_decided_anew() -> Outcome {
    let folder = TaskFolder::open();
    let task = folder.create("a task", &session("local_a")).id;
    let theirs = Store::folder(folder.root());
    let applier = Applier::of(Store::folder(folder.root()), []);
    let store = Store::folder(folder.root()).handing(applier);
    let mut asked = Vec::new();
    let refused = store.write(|write| {
        let events = write.load(&task)?.events.len();
        if asked.is_empty() {
            let writer = Writer {
                session: &session("local_b"),
                routing: folder.routing(),
                carry: &mut NoCarry,
            };
            theirs.append(&task, |_| Ok::<_, LoadError>(body("B1")), writer, None)?;
        }
        asked.push(events);
        Err::<Infallible, LoadError>(StoreError::NotTaken(events.to_string()).into())
    });
    assert_eq!(asked, [asked[0], asked[0] + 1]);
    let refused = refused.expect_err("a refusal").to_string();
    assert!(refused.contains(&asked[1].to_string()), "{refused}");
    Ok(())
}

/// Nobody who applies writes.
struct Nobody;

impl Way for Nobody {
    fn hand(&self, _: &Handed) -> Result<Hand, StoreError> {
        Err(StoreError::NotTaken("nobody is there".to_owned()))
    }
}

/// Break: write by itself where nobody takes the write.
#[test]
fn a_write_that_nobody_takes_changes_nothing() -> Outcome {
    let folder = TaskFolder::open();
    let store = Store::folder(folder.root()).handing(Nobody);
    let written = store.write(|write| write.add_rows(&[Line { text: "alone" }], "said"));
    assert!(
        matches!(written, Err(StoreError::NotTaken(_))),
        "{written:?}"
    );
    assert_eq!(folder.store().read_log("gripes")?, "");
    Ok(())
}

/// Breaks: take a path with a line end, which begins a command of its own in git's stream; one that climbs out, or is
/// hidden; one in capitals, which some disks find as another; a file that co makes from others; an older part of a log;
/// a file among a task's threads that is no Markdown, or in capitals that name no change; a change's name elsewhere; a log's text put whole; a text for a task without its log; or half a line.
#[test]
fn a_payload_changes_no_file_that_a_command_does_not_write() -> Outcome {
    let folder = TaskFolder::open();
    let applier = Store::folder(folder.root());
    let payload = |added: &str, replaced: &str, kinds: &str| -> Handed {
        serde_json::from_str(&format!(
            "{{\"read\":{{\"gripes/events.jsonl\":null}},\"names\":null,\"added\":[{added}],\"replaced\":[{replaced}],\"kinds\":[{kinds}]}}"
        ))
        .expect("a write's form")
    };
    let bad = [
        payload(r#"["gripes/events.jsonl\nD T-0001","{}\n"]"#, "", ""),
        payload(r#"["../gripes/events.jsonl","{}\n"]"#, "", ""),
        payload(r#"["/gripes/events.jsonl","{}\n"]"#, "", ""),
        payload(r#"[".git/config","x\n"]"#, "", ""),
        payload(r#"["T-0001/status.md","x\n"]"#, "", ""),
        payload(r#"["page/events.txt","x\n"]"#, "", ""),
        payload(r#"["Gripes/events.jsonl","{}\n"]"#, "", ""),
        payload(r#"["T-0001/Events.jsonl","{}\n"]"#, "", ""),
        payload(r#"["T-0001/events-0001.jsonl","{}\n"]"#, "", ""),
        payload(r#"["T-0001/events-9999.jsonl","{}\n"]"#, "", ""),
        payload(r#"["T-0001/answers.jsonl","{}\n"]"#, "", ""),
        payload(r#"["T-0001/threads/ada-app-1.txt","x\n"]"#, "", ""),
        payload(r#"["T-0001/threads/ada-app-1","x\n"]"#, "", ""),
        payload(r#"["T-0001/threads/C-one.md","x\n"]"#, "", ""),
        payload(r#"["T-0001/C-0001.md","x\n"]"#, "", ""),
        payload(r#"["messages/0001.jsonl","{}\n"]"#, "", ""),
        payload(r#"["T-0001/intake.md","mine"]"#, "", ""),
        payload(r#"["gripes/events.jsonl","{}"]"#, "", ""),
        payload("", r#"["gripes/events.jsonl",""]"#, ""),
        payload("", r#"["T-0001/plan.md","mine"]"#, ""),
        payload(r#"["gripes/events.jsonl","{}\n"]"#, "", r#""a\nb""#),
    ];
    for handed in bad {
        let taken = applier.take(&handed, |_| Ok::<_, Wrong>(()));
        assert!(
            matches!(taken, Err(Wrong::Shape(_))),
            "{handed:?}: {taken:?}"
        );
    }
    let whole = payload("", r#"["T-0001/Intake.md","mine"]"#, "");
    let taken = applier.take(&whole, |_| Ok::<_, Wrong>(()));
    assert!(
        matches!(taken, Err(Wrong::Shape(NotOurs::Path(_)))),
        "{taken:?}"
    );
    let change: ChangeId = "C-0001".parse()?;
    let thread = Task::thread_path(&ChangeName::from(change));
    let good = [
        payload(&format!(r#"["T-0001/{thread}","x\n"]"#), "", "\"said\""),
        payload(r#"["T-0001/threads/ada-app-1.md","x\n"]"#, "", "\"said\""),
        payload(r#"["gripes/events.jsonl","{}\n"]"#, "", "\"said\""),
    ];
    for handed in good {
        assert_eq!(applier.take(&handed, |_| Ok::<_, Wrong>(()))?, Hand::Kept);
    }
    Ok(())
}

/// Breaks: let a payload say what a task's `status.md` holds; or let lines go to the end of a text that stands, where the
/// owner's words are.
#[test]
fn a_payload_adds_nothing_to_the_texts_of_a_standing_task() -> Outcome {
    let folder = TaskFolder::open();
    let task = folder.create("one", &session("local_a")).id;
    let status = format!(
        r#"{{"read":{{}},"names":null,"added":[["gripes/events.jsonl","{{}}\n"]],"replaced":[],"status":{{"{task}":"mine"}},"kinds":[]}}"#
    );
    assert!(serde_json::from_str::<Handed>(&status).is_err());

    let line = serde_json::to_string("{}\n")?;
    let added = format!(
        r#"[["{task}/events.jsonl",{line}],["{task}/intake.md","He said more."]]"#
    );
    let handed: Handed = serde_json::from_str(&format!(
        r#"{{"read":{{}},"names":null,"added":{added},"replaced":[],"kinds":[]}}"#
    ))?;
    let before = fs::read(folder.root().join(&task).join("events.jsonl"))?;
    let applier = Store::folder(folder.root());
    let taken = applier.take(&handed, |_| Ok::<_, Wrong>(()));
    assert!(
        matches!(taken, Err(Wrong::Shape(NotOurs::Standing(_)))),
        "{taken:?}"
    );
    let after = fs::read(folder.root().join(&task).join("events.jsonl"))?;
    assert_eq!(before, after);
    Ok(())
}

/// Breaks: go by the path again once the folder was looked at; for a new line, a new text, or a write taken back.
#[test]
fn a_folder_that_turns_into_a_link_meanwhile_leads_no_write_out() -> Outcome {
    let folder = TaskFolder::open();
    let task = folder.create("one", &session("local_a")).id;
    let outside = folder.suite().root().join("outside");
    let store = Store::folder(folder.root());
    store.write(|write| write.add_rows(&[Line { text: "in" }], "said"))?;
    let turn = |name: &str| -> std::io::Result<()> {
        let own = folder.root().join(name);
        fs::rename(&own, &outside)?;
        symlink(&outside, &own)
    };
    let back = |name: &str| -> std::io::Result<()> {
        let own = folder.root().join(name);
        fs::remove_file(&own)?;
        fs::rename(&outside, &own)
    };

    let line = store.write(|write| {
        write.add_rows(&[Line { text: "out" }], "said")?;
        turn("gripes").expect("the folder turns into a link");
        Ok::<_, StoreError>(())
    });
    assert!(line.is_err(), "{line:?}");
    back("gripes")?;
    assert_eq!(store.read_log("gripes")?, "{\"text\": \"in\"}\n");

    let plan = folder.root().join(&task).join("plan.md");
    let before = fs::read(&plan)?;
    let text = store.write(|write| {
        let new = |_: &str| Ok::<_, StoreError>("mine".to_owned());
        write.replace(&task, TaskFile::Plan, new, "plan")?;
        turn(&task).expect("the folder turns into a link");
        Ok::<_, StoreError>(())
    });
    assert!(text.is_err(), "{text:?}");
    back(&task)?;
    assert_eq!(fs::read(&plan)?, before);
    Ok(())
}

/// Break: open a folder or a file of the store through a link.
#[test]
fn a_planted_link_leads_no_write_out_of_the_store() -> Outcome {
    for at in ["gripes", "gripes/events.jsonl"] {
        let folder = TaskFolder::open();
        let outside = folder.suite().root().join("outside");
        fs::create_dir_all(&outside)?;
        fs::write(outside.join("events.jsonl"), "")?;
        let link = folder.root().join(at);
        fs::create_dir_all(link.parent().ok_or("a folder above")?)?;
        let target = match at {
            "gripes" => outside.clone(),
            _ => outside.join("events.jsonl"),
        };
        symlink(target, &link)?;
        let applier = Applier::of(Store::folder(folder.root()), []);
        let store = Store::folder(folder.root()).handing(applier);
        let refused =
            store.write(|write| write.add_rows(&[Line { text: "out" }], "said"));
        assert!(
            matches!(refused, Err(StoreError::NotTaken(_))),
            "{at}: {refused:?}"
        );
        assert_eq!(
            fs::read_to_string(outside.join("events.jsonl"))?,
            "",
            "{at}"
        );
    }
    Ok(())
}
