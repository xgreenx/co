//! The index of every task: kept from one ask to the next, and equal to a whole fold after any change.

use std::{
    collections::BTreeMap,
    error::Error,
    fs::{
        self,
        OpenOptions,
        Permissions,
    },
    io::Write as _,
    os::unix::fs::{
        PermissionsExt as _,
        symlink,
    },
    path::PathBuf,
    process::Command,
    sync::Arc,
};

use co_core::{
    Assigned,
    Body,
    Created,
    Decision,
    Event,
    Joined,
    NamesChange as _,
    PrJoined,
    StepTaken,
    TakeSaid,
    Taken,
    Unassigned,
    Verdict,
    WindowGranted,
};
use co_fixtures::{
    Suite,
    assert_alike,
    tasks::{
        commit_id,
        linked,
        pull,
        subject,
    },
};
use co_store::{
    index::{
        Index,
        Shared,
    },
    store::Store,
    task::{
        Listing,
        Task,
        Tasks as _,
    },
};

type Outcome = Result<(), Box<dyn Error>>;

const AT: &str = "2026-12-15T10:00:00+00:00";
const URL: &str = "https://github.com/ada/company/pull/9";
const REPO: &str = "acme/infra";

/// A plain folder of task logs, each line written as a co write appends it.
struct Logs {
    store: Store,
    root: PathBuf,
    _suite: Suite,
}

impl Logs {
    fn open() -> Result<Logs, Box<dyn Error>> {
        let suite = Suite::open()?;
        let root = suite.root().join("tasks");
        fs::create_dir_all(&root)?;
        Ok(Logs {
            store: Store::folder(&root),
            root,
            _suite: suite,
        })
    }

    /// `text` added to the end of `task_id`'s log.
    fn add(&self, task_id: &str, text: &str) -> Outcome {
        self.add_bytes(task_id, text.as_bytes())
    }

    /// `data` added to the end of `task_id`'s log, as given.
    fn add_bytes(&self, task_id: &str, data: &[u8]) -> Outcome {
        let folder = self.root.join(task_id);
        fs::create_dir_all(&folder)?;
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(folder.join("events.jsonl"))?
            .write_all(data)?;
        Ok(())
    }

    /// `bodies` added to `task_id`'s log, each by `who`.
    fn write(&self, task_id: &str, bodies: &[(&str, Body)]) -> Outcome {
        self.write_at(AT, task_id, bodies)
    }

    /// The same, each at `at`.
    fn write_at(&self, at: &str, task_id: &str, bodies: &[(&str, Body)]) -> Outcome {
        let mut text = String::new();
        for (who, body) in bodies {
            let event = Event {
                at: at.parse()?,
                session: (*who).into(),
                body: body.clone(),
            };
            text.push_str(&event.to_json()?);
            text.push('\n');
        }
        self.add(task_id, &text)
    }

    /// The index the store keeps, checked equal to that of a store opened anew, which folds every log whole.
    fn updated(&self) -> Result<Arc<Index>, Box<dyn Error>> {
        let kept = self.store.index()?;
        assert_alike!(kept, Store::folder(&self.root).index()?);
        Ok(kept)
    }
}

fn created() -> Body {
    Created {
        title: "Scan".into(),
        repos: vec![REPO.into()],
        differs: None,
    }
    .into()
}

fn assigned(role: &str, member: &str) -> Body {
    Assigned {
        role: role.into(),
        member: member.into(),
        name: member.trim_start_matches("local_").into(),
        repo: None,
        reviews: String::new(),
    }
    .into()
}

fn step(step: &str) -> Body {
    noted(step, "")
}

/// A step whose note says `note`.
fn noted(step: &str, note: &str) -> Body {
    StepTaken {
        step: step.into(),
        note: note.into(),
    }
    .into()
}

fn approve(url: &str) -> Body {
    Verdict {
        subject: subject(url).into(),
        sha: Some(commit_id("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")),
        role: "developer".into(),
        decision: Decision::Approve,
        checks: Vec::new(),
        note: String::new(),
        required: vec![vec!["developer".to_owned()]].into(),
        name: String::new(),
        base_sha: None,
        since: None,
        since_bytes: 0,
        unled: false,
        beside: None,
        lifts: BTreeMap::new(),
        judged: Vec::new(),
        answered: Vec::new(),
        back: Vec::new(),
        act: None,
        taken: None,
        rounds: Vec::new(),
        from_summary: false,
        findings: Vec::new(),
        read: None,
        since_base: None,
    }
    .into()
}

fn window() -> Body {
    WindowGranted {
        entry: "e1".into(),
        scopes: vec![REPO.into()],
        until: "2026-12-16T10:00:00+00:00".into(),
        words: "you can deploy".into(),
        said: AT.into(),
        conversation: "c".into(),
        acts_only: false,
    }
    .into()
}

/// Three tasks: one open with the member, one closed holding PR 9's link and a window, one closed.
fn readers() -> Result<Logs, Box<dyn Error>> {
    let logs = Logs::open()?;
    let joined = Joined {
        claude_session: "claude-member".into(),
    };
    logs.write(
        "T-0001",
        &[
            ("local_manager", created()),
            ("local_manager", assigned("developer", "local_member")),
            ("local_member", joined.into()),
        ],
    )?;
    let closed = |extra: Vec<(&'static str, Body)>| {
        let mut bodies = vec![("local_manager", created())];
        bodies.extend(extra);
        bodies.push(("local_manager", step("done")));
        bodies
    };
    logs.write(
        "T-0002",
        &closed(vec![
            ("local_member", linked(URL)),
            ("local_manager", window()),
        ]),
    )?;
    logs.write("T-0003", &closed(Vec::new()))?;
    Ok(logs)
}

fn ids<'t>(tasks: impl IntoIterator<Item = &'t Task>) -> Vec<&'t str> {
    tasks.into_iter().map(|task| task.id.as_str()).collect()
}

/// The tasks behind a pull request.
trait Linking {
    /// The tasks that link the pull request `url`.
    fn linking(&self, url: &str) -> Vec<&str>;
}

impl Linking for Index {
    fn linking(&self, url: &str) -> Vec<&str> {
        ids(self
            .tasks()
            .filter(|task| task.prs.contains_key(&pull(url))))
    }
}

/// A log cut into parts reads as the whole one, on the disk and by the kept index, at each moment of a cut. Breaks: leave
/// a part out; order parts by their names; count the lines twice that a cut wrote and has not yet taken out; or lose
/// what a write adds after a cut that never ended.
#[test]
fn a_log_in_parts_reads_as_the_whole_one() -> Outcome {
    let logs = readers()?;
    let folder = logs.root.join("T-0001");
    let steps: Vec<(&str, Body)> = (0..6)
        .map(|n| ("local_member", noted("execution", &n.to_string())))
        .collect();
    logs.write("T-0001", &steps)?;
    let whole = logs.store.load("T-0001")?;
    let text = fs::read_to_string(folder.join("events.jsonl"))?;
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let read = |moment: &str| -> Outcome {
        assert_alike!(logs.store.load("T-0001")?, whole, "{moment}");
        assert_alike!(
            logs.updated()?.task(&"T-0001".parse()?),
            Some(&whole),
            "{moment}"
        );
        Ok(())
    };
    read("whole")?;
    fs::write(folder.join("events-9999.jsonl"), lines[..3].concat())?;
    fs::write(folder.join("events.jsonl"), lines[3..].concat())?;
    read("one part")?;
    // The reader has `events.jsonl` from before a write and the cut that followed it.
    fs::write(folder.join("events-10000.jsonl"), lines[3..].concat())?;
    fs::write(folder.join("events.jsonl"), lines[3..4].concat())?;
    read("a part that holds more than the file read before it")?;
    fs::write(folder.join("events.jsonl"), lines[3..].concat())?;
    fs::write(folder.join("events-10000.jsonl"), lines[3..5].concat())?;
    read("a cut that has written its part")?;
    fs::write(folder.join("events.jsonl"), lines[3..5].concat())?;
    logs.add("T-0001", &lines[5..].concat())?;
    read("a line more after a cut that did not end")?;
    fs::write(folder.join("events.jsonl"), lines[5..].concat())?;
    read("two parts")?;
    symlink(
        folder.join("events.jsonl"),
        folder.join("events-10001.jsonl"),
    )?;
    read("a link is no part")
}

/// The index reads a closed part once and shares its events with who holds the task from before: what changes is the last
/// file. Breaks: fold every part again after each write; or copy the closed events.
#[test]
fn a_closed_part_of_a_log_is_read_once() -> Outcome {
    let logs = readers()?;
    let folder = logs.root.join("T-0001");
    fs::rename(
        folder.join("events.jsonl"),
        folder.join("events-0001.jsonl"),
    )?;
    logs.write("T-0001", &[("local_member", noted("execution", "first"))])?;
    let id = "T-0001".parse()?;
    let closed = logs.updated()?.task(&id).ok_or("no task")?.events.len() - 1;
    let held = logs.store.index()?;
    let before = held.task(&id).ok_or("no task")?;
    fs::write(folder.join("events-0001.jsonl"), "no event\n")?;
    logs.write("T-0001", &[("local_member", noted("execution", "second"))])?;
    let index = logs.store.index()?;
    let after = index.task(&id).ok_or("no task")?;
    assert_eq!(after.events.len(), before.events.len() + 1);
    assert!(closed > 0, "no closed event");
    let mut events = before.events.iter().zip(&after.events).take(closed);
    assert!(events.all(|(was, is)| Arc::ptr_eq(was, is)));
    Ok(())
}

/// A log that grew gives its new lines alone, to the index and to a write. Breaks: read the lines from before once more; or
/// take a line without its end for a whole one in a write.
#[test]
fn a_log_that_grew_gives_its_new_lines_alone() -> Outcome {
    let logs = readers()?;
    let (id, name) = ("T-0001".parse()?, "T-0001");
    let before = logs.updated()?;
    let before = &before.task(&id).ok_or("no task")?.events;
    let holds = |events: &[Arc<Event>]| {
        let mut pairs = before.iter().zip(events);
        pairs.all(|(was, is)| Arc::ptr_eq(was, is))
    };
    logs.write(name, &[("local_member", noted("execution", "second"))])?;
    let index = logs.store.index()?;
    let after = &index.task(&id).ok_or("no task")?.events;
    assert_eq!(after.len(), before.len() + 1);
    assert!(holds(after), "the index");
    let written = logs.store.write(|write| write.load(name))?;
    assert_eq!(written.events.len(), after.len());
    assert!(holds(&written.events), "a write");

    let log = logs.root.join(name).join("events.jsonl");
    let whole = fs::read_to_string(&log)?;
    fs::write(&log, format!("{whole}{{\"at\""))?;
    let kept = logs.store.index()?;
    let kept = kept.task(&id).ok_or("no task")?;
    assert_eq!(kept.events.len(), after.len());
    assert!(logs.store.write(|write| write.load(name)).is_err());
    Ok(())
}

/// test_a_task_created_again_after_done_is_open: each `created` starts a new intake, so a log created again after
/// `done` is open, in the index kept current as in a whole fold.
#[test]
fn a_task_created_again_after_done_is_open() -> Outcome {
    let logs = readers()?;
    logs.store.index()?;
    logs.write("T-0003", &[("local_manager", created())])?;
    let index = logs.updated()?;
    assert_eq!(ids(index.open()), ["T-0001", "T-0003"]);
    Ok(())
}

/// A task's log that is a link or a named pipe is no log, as the store's own reads take it: the index neither waits
/// on the pipe nor folds the linked log under another id.
#[test]
fn a_log_that_is_a_link_or_a_named_pipe_is_no_log() -> Outcome {
    let logs = readers()?;
    logs.store.index()?;
    let (linked, piped) = (logs.root.join("T-0005"), logs.root.join("T-0006"));
    fs::create_dir_all(&linked)?;
    symlink(
        logs.root.join("T-0001").join("events.jsonl"),
        linked.join("events.jsonl"),
    )?;
    fs::create_dir_all(&piped)?;
    let made = Command::new("mkfifo")
        .arg(piped.join("events.jsonl"))
        .status()?;
    assert!(made.success(), "mkfifo");
    let index = logs.updated()?;
    assert_eq!(ids(index.tasks()), ["T-0001", "T-0002", "T-0003"]);
    Ok(())
}

/// Break: fold every log at each ask, and no task is shared; or look at no stamp, and the write stays unseen.
#[test]
fn the_store_reads_again_only_the_task_whose_log_changed() -> Outcome {
    let logs = readers()?;
    let before = logs.store.tasks()?;
    logs.write("T-0003", &[("local_manager", created())])?;
    let after = logs.store.tasks()?;
    let shared = before
        .tasks
        .iter()
        .zip(&after.tasks)
        .map(|(old, new)| Arc::ptr_eq(old, new));
    assert_eq!(shared.collect::<Vec<_>>(), [true, true, false]);
    // Who listed the tasks before the write keeps them as they were.
    let open = |listing: &Listing| listing.iter().map(Task::open).collect::<Vec<_>>();
    assert_eq!(
        (open(&before), open(&after)),
        (vec![true, false, false], vec![true, false, true])
    );
    Ok(())
}

/// Breaks: read the log at each ask for one task; miss a write; or read the other tasks' logs for it.
#[test]
fn one_task_is_shared_until_its_own_log_changes() -> Outcome {
    let logs = readers()?;
    let first = logs.store.shared("T-0001")?;
    assert_alike!(*first, logs.store.load("T-0001")?);
    logs.write("T-0003", &[("local_manager", created())])?;
    assert!(Arc::ptr_eq(&first, &logs.store.shared("T-0001")?));
    logs.write("T-0001", &[("local_member", noted("execution", "more"))])?;
    let after = logs.store.shared("T-0001")?;
    assert_eq!(after.events.len(), first.events.len() + 1);
    // The index of all tasks goes on from it.
    let listed = logs.updated()?;
    assert!(
        listed
            .share(&after)
            .is_some_and(|kept| Arc::ptr_eq(&kept, &after))
    );
    assert!(logs.store.shared("T-0009").is_err());
    Ok(())
}

/// Breaks: tell it only where every log is looked at; or lose it once the task's own log grows; or tell a task nothing where
/// the log of the other one was read alone.
#[test]
fn a_task_knows_who_wrote_a_part_of_its_change_by_a_row_of_another() -> Outcome {
    let logs = readers()?;
    let made = |row: &str, member: &'static str| {
        let taken = Taken {
            role: "developer".to_owned(),
            member: member.to_owned(),
            name: member.replace("local_", ""),
            row: row.to_owned(),
            repos: vec![REPO.to_owned()],
            word: None,
            leaves: None,
            said: TakeSaid::default(),
        };
        let joined = PrJoined {
            url: pull(URL).into(),
            rows: vec![row.to_owned()],
        };
        [(member, taken.into()), (member, joined.into())]
    };
    logs.write(
        "T-0007",
        &[("local_manager", created()), ("local_manager", linked(URL))],
    )?;
    logs.write("T-0008", &[("local_manager", created())])?;
    logs.write("T-0008", &made("Roof", "local_late"))?;
    let knows = |task: &Task, member: &str| {
        let writers = task.written_elsewhere.get(&pull(URL).name());
        writers.is_some_and(|writers| writers.contains(member))
    };
    let index = logs.updated()?;
    assert!(
        index
            .tasks()
            .any(|task| task.id == "T-0007" && knows(task, "local_late"))
    );

    logs.write("T-0007", &[("local_member", noted("execution", "more"))])?;
    let alone = logs.store.shared("T-0007")?;
    assert!(knows(&alone, "local_late"), "its log alone was read");
    logs.write("T-0008", &made("Wall", "local_later"))?;
    logs.store.shared("T-0008")?;
    let told = logs.store.shared("T-0007")?;
    assert!(
        knows(&told, "local_later"),
        "the other's log alone was read"
    );
    logs.updated()?;
    Ok(())
}

/// An edit in place before the last line is read, also when the log grew before the next ask. Break: read a log that
/// grew on from its old end, and the old title stays.
#[test]
fn an_edit_that_leaves_the_last_line_is_read() -> Outcome {
    let logs = readers()?;
    let log = logs.root.join("T-0002").join("events.jsonl");
    assert_eq!(logs.store.tasks()?.tasks[1].title, "Scan");
    let edited = fs::read_to_string(&log)?.replacen("Scan", "Span", 1);
    OpenOptions::new()
        .write(true)
        .open(&log)?
        .write_all(edited.as_bytes())?;
    logs.write("T-0002", &[("local_manager", created())])?;
    let listing = logs.store.tasks()?;
    let task = &listing.tasks[1];
    assert_eq!(task.events.len(), edited.lines().count() + 1);
    let first = Event::from_json(edited.lines().next().ok_or("a line")?)?;
    assert_alike!(task.events.first().map(Arc::as_ref), first.as_ref());
    fs::remove_file(&log)?;
    assert_eq!(ids(logs.store.tasks()?.iter()), ["T-0001", "T-0003"]);
    Ok(())
}

/// Break: take only "not found" for no log, and the file fails every ask.
#[test]
fn a_file_named_like_a_task_is_no_task() -> Outcome {
    let logs = readers()?;
    fs::write(logs.root.join("T-0009"), "a note")?;
    let listing = logs.store.tasks()?;
    assert_eq!(ids(listing.iter()), ["T-0001", "T-0002", "T-0003"]);
    assert_eq!(logs.updated()?.broken().len(), 0);
    Ok(())
}

/// Break: answer with the index as it was when a log does not read, and the old task stands for the new one.
#[test]
fn a_log_that_cannot_be_read_is_an_error_and_never_the_old_task() -> Outcome {
    let logs = readers()?;
    logs.store.tasks()?;
    logs.write("T-0003", &[("local_manager", created())])?;
    let log = logs.root.join("T-0003").join("events.jsonl");
    fs::set_permissions(&log, Permissions::from_mode(0o000))?;
    assert!(logs.store.tasks().is_err());
    assert!(logs.store.tasks().is_err(), "the next ask");
    fs::set_permissions(&log, Permissions::from_mode(0o644))?;
    assert!(logs.store.tasks()?.tasks[2].open());
    Ok(())
}

/// test_a_closed_task_is_found_by_the_link_it_holds
#[test]
fn a_closed_task_is_found_by_the_link_it_holds() -> Outcome {
    let logs = readers()?;
    let index = logs.store.index()?;
    assert_eq!(
        index.task_of(&subject(URL))?.map(|task| task.id.as_str()),
        Some("T-0002")
    );
    assert!(
        index
            .task_of(&subject("https://github.com/ada/company/pull/10"))?
            .is_none()
    );
    for (id, at) in [
        ("T-0004", "2030-01-02T10:00:00+00:00"),
        ("T-0005", "2030-01-01T10:00:00+00:00"),
    ] {
        let bodies = [
            ("local_manager", created()),
            ("local_member", linked(URL)),
            ("local_manager", step("done")),
        ];
        logs.write_at(at, id, &bodies)?;
    }
    let index = logs.store.index()?;
    let listing = logs.store.tasks()?;
    for found in [
        index.task_of(&subject(URL))?,
        listing.task_of(&subject(URL)),
    ] {
        assert_eq!(
            found.map(|task| task.id.as_str()),
            Some("T-0004"),
            "the one that closed last"
        );
    }
    Ok(())
}

/// test_task_of's rule: an open task that links the PR comes before a closed one, whatever their ids; two open tasks
/// linking it refuse.
#[test]
fn an_open_task_linking_the_pr_comes_before_a_closed_one() -> Outcome {
    let logs = readers()?;
    logs.write(
        "T-0004",
        &[("local_manager", created()), ("local_member", linked(URL))],
    )?;
    let index = logs.store.index()?;
    assert_eq!(
        index.task_of(&subject(URL))?.map(|task| task.id.as_str()),
        Some("T-0004")
    );
    logs.write(
        "T-0005",
        &[("local_manager", created()), ("local_member", linked(URL))],
    )?;
    match logs.store.index()?.task_of(&subject(URL)) {
        Err(Shared { tasks, .. }) => assert_eq!(tasks, ["T-0004", "T-0005"]),
        other => panic!("not refused: {other:?}"),
    }
    Ok(())
}

/// A request that waits stands once, by the task it belongs to: the open one that links it, else a closed one. Two open
/// tasks leave it to none of them.
#[test]
fn a_waiting_request_is_listed_once_by_its_task() -> Outcome {
    let listed = |logs: &Logs| -> Result<Vec<String>, Box<dyn Error>> {
        let index = logs.store.index()?;
        let shown = index.unsettled().map(|one| {
            let pr = one.pr().map(ToString::to_string).unwrap_or_default();
            format!("{} {pr} {}", one.task.id, one.author)
        });
        Ok(shown.collect())
    };
    let logs = readers()?;
    assert_eq!(listed(&logs)?, [format!("T-0002 {URL} local_member")]);
    let links = [("local_manager", created()), ("local_other", linked(URL))];
    logs.write("T-0004", &links)?;
    assert_eq!(listed(&logs)?, [format!("T-0004 {URL} local_other")]);
    logs.write("T-0005", &links)?;
    assert_eq!(listed(&logs)?, Vec::<String>::new());
    Ok(())
}

/// A log with a line that does not load is named with its file, and every other task is read.
#[test]
fn a_log_that_does_not_load_is_named_beside_the_tasks_that_do() -> Outcome {
    let bad = [
        "{not json",
        r#"{"v":1,"at":"x","kind":["pr"],"session":"s"}"#,
        r#"{"v": 1, "at": "x", "kind": "verdict", "session": "s", "subject": "route", "role": "developer", "decision": "maybe"}"#,
    ];
    for line in bad {
        let logs = readers()?;
        logs.add("T-0003", &format!("{line}\n"))?;
        let index = logs.store.index()?;
        let broken: Vec<_> = index.broken().iter().collect();
        let [(task, why)] = broken[..] else {
            panic!("{line}: {broken:?}");
        };
        assert_eq!(task, "T-0003", "{line}");
        assert!(why.contains("T-0003/events.jsonl"), "{why}");
        assert_eq!(ids(index.tasks()), ["T-0001", "T-0002"], "{line}");
    }
    Ok(())
}

/// test_a_write_in_progress_is_scanned_once: a line cut short is read once its write ends, and once.
#[test]
fn a_line_cut_short_is_read_once_its_write_ends() -> Outcome {
    let logs = readers()?;
    logs.store.index()?;
    let line = Event {
        at: AT.parse()?,
        session: "local_member".into(),
        body: linked("https://github.com/ada/company/pull/11"),
    }
    .to_json()?;
    let (head, tail) = line.split_at(line.len() / 2);
    logs.add("T-0001", head)?;
    let index = logs.updated()?;
    let added = "https://github.com/ada/company/pull/11";
    assert_eq!(index.linking(added), Vec::<&str>::new());
    assert_eq!(
        (ids(index.open()), index.broken().len()),
        (vec!["T-0001"], 0),
        "a write in progress breaks nothing"
    );
    logs.add("T-0001", &format!("{tail}\n"))?;
    let index = logs.updated()?;
    assert_eq!(index.linking(added), ["T-0001"]);
    Ok(())
}

/// A log written over is folded again: replaced by a rename, as git and a write by rename replace it; cut shorter; or
/// its last line read changed in place.
#[test]
fn a_log_written_over_is_folded_again() -> Outcome {
    let logs = readers()?;
    logs.store.index()?;
    let log = logs.root.join("T-0002").join("events.jsonl");
    let text = fs::read_to_string(&log)?;
    let renamed = logs.root.join("T-0002").join("events.jsonl.new");
    fs::write(&renamed, text.replace("company/pull/9", "company/pull/8"))?;
    fs::rename(&renamed, &log)?;
    let index = logs.updated()?;
    assert_eq!(index.linking(URL), Vec::<&str>::new());
    let first = text
        .lines()
        .next()
        .map(|line| format!("{line}\n"))
        .unwrap_or_default();
    OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(&log)?
        .write_all(first.as_bytes())?;
    let index = logs.updated()?;
    assert_eq!(ids(index.open()), ["T-0001", "T-0002"]);
    let retitled = first.replace("\"Scan\"", "\"Scam\"");
    OpenOptions::new()
        .write(true)
        .open(&log)?
        .write_all(retitled.as_bytes())?;
    let index = logs.updated()?;
    assert_eq!(
        index
            .tasks()
            .find(|task| task.id == "T-0002")
            .map(|task| task.title.as_str()),
        Some("Scam")
    );
    fs::remove_dir_all(logs.root.join("T-0002"))?;
    let index = logs.updated()?;
    assert_eq!(ids(index.tasks()), ["T-0001", "T-0003"]);
    Ok(())
}

/// A last line holding bytes that are no UTF-8 inside a string folds, and so does the line after it.
#[test]
fn a_last_line_with_bytes_that_are_no_utf8_folds() -> Outcome {
    let logs = Logs::open()?;
    let line = |who: &str, body: Body, bad: usize| -> Result<Vec<u8>, Box<dyn Error>> {
        let event = Event {
            at: AT.parse()?,
            session: who.into(),
            body,
        };
        let text = event.to_json()?.replace("BAD", &"\u{1}".repeat(bad));
        let mut data: Vec<u8> = text
            .bytes()
            .map(|byte| if byte == 1 { 0xFF } else { byte })
            .collect();
        data.push(b'\n');
        Ok(data)
    };
    let scan = Created {
        title: "Scan BAD".into(),
        repos: vec![REPO.into()],
        differs: None,
    };
    logs.add_bytes("T-0001", &line("local_manager", scan.into(), 1)?)?;
    logs.store.index()?;
    logs.write("T-0001", &[("local_manager", step("triage"))])?;
    logs.updated()?;
    logs.add_bytes(
        "T-0001",
        &line("local_manager", noted("execution", "BAD"), 600)?,
    )?;
    logs.updated()?;
    logs.write("T-0001", &[("local_member", linked(URL))])?;
    let index = logs.updated()?;
    assert_eq!(index.linking(URL), ["T-0001"]);
    Ok(())
}

/// A line that breaks a log after one of a kind this version skips is named as a whole fold names it: by the event's
/// number among the events read, not the line's.
#[test]
fn a_log_broken_by_a_new_line_is_named_as_a_whole_fold_names_it() -> Outcome {
    let logs = readers()?;
    logs.store.index()?;
    logs.add(
        "T-0001",
        "{\"v\": 1, \"kind\": \"a-kind-to-come\", \"at\": \"x\", \"session\": \"s\"}\n",
    )?;
    logs.updated()?;
    logs.write("T-0001", &[("local_manager", step("nowhere"))])?;
    let index = logs.updated()?;
    let said = index.broken().get("T-0001").ok_or("broken")?;
    assert!(said.contains("T-0001/events.jsonl: event 4:"), "{said}");
    Ok(())
}

/// A line of a kind this version does not know, as an older co meets a newer one's, leaves its task as it was: the
/// events before and after it count. Break: refuse a line of an unknown kind.
#[test]
fn a_kind_to_come_leaves_its_task_readable() -> Outcome {
    let logs = readers()?;
    let before = logs.store.index()?;
    logs.add(
        "T-0001",
        &format!("{{\"v\":1,\"at\":\"{AT}\",\"kind\":\"a-kind-to-come\",\"session\":\"s\",\"to\":\"now\"}}\n"),
    )?;
    let after = logs.store.index()?;
    assert!(after.broken().is_empty(), "{:?}", after.broken());
    assert_alike!(
        before.tasks().collect::<Vec<_>>(),
        after.tasks().collect::<Vec<_>>()
    );
    logs.write("T-0001", &[("local_manager", step("done"))])?;
    let closed = logs.store.index()?;
    assert!(
        closed
            .tasks()
            .any(|task| task.id == "T-0001" && !task.open())
    );
    Ok(())
}

/// A sequence of numbers no test run changes, to pick the events of the appends below.
struct Picks(u64);

impl Picks {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below as u64) as usize
    }
}

/// After appends of every kind, the kept index equals a whole fold.
#[test]
fn the_kept_index_equals_a_whole_fold_after_any_appends() -> Outcome {
    let logs = readers()?;
    logs.store.index()?;
    let tasks = ["T-0001", "T-0002", "T-0003", "T-0005"];
    let members = ["local_member", "local_rev-1", "local_perf-1", "local_gone"];
    let roles = ["developer", "architect", "team-lead", "security-auditor"];
    let urls = [URL, "https://github.com/ada/company/pull/10"];
    let mut picks = Picks(0x5eed_c0de);
    for _ in 0..300 {
        let task = tasks[picks.next(tasks.len())];
        let who = members[picks.next(members.len())];
        match picks.next(12) {
            9 => logs.add(
                task,
                "{\"v\": 1, \"kind\": \"a-kind-to-come\", \"at\": \"x\", \"session\": \"s\"}\n",
            )?,
            10 => logs.write("T-0006", &[(who, step("nowhere"))])?,
            pick => {
                let body = match pick {
                    0 => created(),
                    1 | 2 => assigned(roles[picks.next(roles.len())], who),
                    3 => Unassigned { member: who.into() }.into(),
                    4 => step(["triage", "execution", "done"][picks.next(3)]),
                    5 => linked(urls[picks.next(urls.len())]),
                    6 => approve(urls[picks.next(urls.len())]),
                    7 => window(),
                    8 => noted(
                        "execution",
                        ["P-0002", "a T-0001 note", "M-1x", "D-126."][picks.next(4)],
                    ),
                    _ => Joined {
                        claude_session: format!("claude-{}", picks.next(3)),
                    }
                    .into(),
                };
                logs.write(task, &[(who, body)])?;
            }
        }
        logs.updated()?;
    }
    let index = logs.updated()?;
    assert!(
        index.tasks().count() >= 3,
        "the appends left tasks that load"
    );
    assert!(
        index.broken().contains_key("T-0006"),
        "a step no task takes breaks its log"
    );
    Ok(())
}

/// What a kept task takes in memory grows with what its events say: its list has room for them alone, an event takes
/// there no more than a pointer to its body, and the groups that verdict after verdict names lie there once.
#[test]
fn a_kept_task_holds_its_events_without_spare_room() -> Outcome {
    let logs = Logs::open()?;
    let needing = |role: &str| {
        let mut body = approve(URL);
        if let Body::Verdict(verdict) = &mut body {
            verdict.required = vec![vec![role.to_owned()]].into();
        }
        ("local_member", body)
    };
    let events = [
        ("local_manager", created()),
        needing("developer"),
        ("local_manager", step("triage")),
        needing("developer"),
        needing("team-lead"),
    ];
    logs.write("T-0001", &events)?;
    let index = logs.updated()?;
    let task = index.tasks().next().ok_or("no task")?;
    assert_eq!(
        (task.events.len(), task.events.capacity()),
        (events.len(), events.len())
    );
    assert_eq!(size_of::<Body>(), 2 * size_of::<usize>());
    let needs: Vec<_> = task.verdicts().map(|given| &given.body.required).collect();
    let [first, second, other] = needs.as_slice() else {
        return Err(format!("{} verdicts", needs.len()).into());
    };
    assert!(
        Arc::ptr_eq(first, second),
        "the same groups lie there twice"
    );
    assert_ne!(first, other);
    Ok(())
}
