//! The lookups across tasks the daemon answers, from an index folded once and kept current from where each log was last
//! read. It keeps each line's cited ids and equals a whole fold after any appends.

use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use co_core::daemon::{self, Caller, Daemon, Handler, Unanswered};
use co_core::{
    Assigned, Body, Created, Decision, Event, Joined, PrLinked, StepTaken, Unassigned, Verdict, WindowGranted,
};
use co_core::{IdError, TaskId};
use co_fixtures::{Suite, member_name};
use co_store::index::{Holder, Index, IndexError, Lookups};
use co_store::lookup::{Found, Lookup, LookupRoute, Membership};
use co_store::store::Store;
use co_store::task::Task;
use serde_json::value::{RawValue, to_raw_value};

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
        let mut text = String::new();
        for (who, body) in bodies {
            let event = Event {
                at: AT.parse()?,
                session: (*who).into(),
                body: body.clone(),
            };
            text.push_str(&event.to_json()?);
            text.push('\n');
        }
        self.add(task_id, &text)
    }

    /// `index` taken current with `task_id`'s log, and checked equal to a whole fold of the store.
    fn updated(&self, index: &mut Index, task_id: &str) -> Outcome {
        index.update(&self.store, task_id)?;
        assert_eq!(*index, Index::of(&self.store)?, "after an append to {task_id}");
        Ok(())
    }
}

fn created() -> Body {
    Created {
        title: "Scan".into(),
        repos: vec![REPO.into()],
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

fn linked(url: &str) -> Body {
    PrLinked {
        url: url.into(),
        author: String::new(),
    }
    .into()
}

fn approve(url: &str) -> Body {
    Verdict {
        subject: url.into(),
        sha: Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into()),
        role: "developer".into(),
        decision: Decision::Approve,
        checks: Vec::new(),
        note: String::new(),
        required: vec![vec!["developer".into()]],
        name: String::new(),
        base_sha: None,
        since: None,
        since_bytes: 0,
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
        &closed(vec![("local_member", linked(URL)), ("local_manager", window())]),
    )?;
    logs.write("T-0003", &closed(Vec::new()))?;
    Ok(logs)
}

fn ids<'t>(tasks: impl IntoIterator<Item = &'t Task>) -> Vec<&'t str> {
    tasks.into_iter().map(|task| task.id.as_str()).collect()
}

/// test_a_task_created_again_after_done_is_open: each `created` starts a new intake, so a log created again after
/// `done` is open, in the index kept current as in a whole fold.
#[test]
fn a_task_created_again_after_done_is_open() -> Outcome {
    let logs = readers()?;
    let mut index = Index::of(&logs.store)?;
    logs.write("T-0003", &[("local_manager", created())])?;
    logs.updated(&mut index, "T-0003")?;
    assert_eq!(ids(index.open()), ["T-0001", "T-0003"]);
    Ok(())
}

/// A task's log that is a link or a named pipe is no log, as the store's own reads take it: the index neither waits
/// on the pipe nor folds the linked log under another id.
#[test]
fn a_log_that_is_a_link_or_a_named_pipe_is_no_log() -> Outcome {
    let logs = readers()?;
    let mut index = Index::of(&logs.store)?;
    let (linked, piped) = (logs.root.join("T-0005"), logs.root.join("T-0006"));
    fs::create_dir_all(&linked)?;
    std::os::unix::fs::symlink(
        logs.root.join("T-0001").join("events.jsonl"),
        linked.join("events.jsonl"),
    )?;
    fs::create_dir_all(&piped)?;
    let made = std::process::Command::new("mkfifo")
        .arg(piped.join("events.jsonl"))
        .status()?;
    assert!(made.success(), "mkfifo");
    logs.updated(&mut index, "T-0005")?;
    logs.updated(&mut index, "T-0006")?;
    assert_eq!(ids(index.tasks()), ["T-0001", "T-0002", "T-0003"]);
    Ok(())
}

/// test_memberships_build_open_tasks_alone
#[test]
fn memberships_are_of_open_tasks_alone() -> Outcome {
    let logs = readers()?;
    logs.write("T-0003", &[("local_manager", assigned("architect", "local_member"))])?;
    let index = Index::of(&logs.store)?;
    let held = index.memberships(&logs.store, "member")?;
    assert_eq!(
        held.iter()
            .map(|(task, role)| (task.id.as_str(), *role))
            .collect::<Vec<_>>(),
        [("T-0001", "developer")]
    );
    assert_eq!(
        index.memberships(&logs.store, "local_member")?,
        [],
        "by name, not by session"
    );
    assert_eq!(ids(index.open()), ["T-0001"]);
    Ok(())
}

/// test_a_closed_task_is_found_by_the_link_it_holds
#[test]
fn a_closed_task_is_found_by_the_link_it_holds() -> Outcome {
    let logs = readers()?;
    let index = Index::of(&logs.store)?;
    assert_eq!(index.task_of(URL)?.map(|task| task.id.as_str()), Some("T-0002"));
    assert!(index.task_of("https://github.com/ada/company/pull/10")?.is_none());
    logs.write(
        "T-0004",
        &[
            ("local_manager", created()),
            ("local_member", linked(URL)),
            ("local_manager", step("done")),
        ],
    )?;
    let index = Index::of(&logs.store)?;
    assert_eq!(
        index.task_of(URL)?.map(|task| task.id.as_str()),
        Some("T-0002"),
        "the first closed one"
    );
    Ok(())
}

/// test_task_of's rule: an open task that links the PR comes before a closed one, whatever their ids; two open tasks
/// linking it refuse.
#[test]
fn an_open_task_linking_the_pr_comes_before_a_closed_one() -> Outcome {
    let logs = readers()?;
    logs.write("T-0004", &[("local_manager", created()), ("local_member", linked(URL))])?;
    let index = Index::of(&logs.store)?;
    assert_eq!(index.task_of(URL)?.map(|task| task.id.as_str()), Some("T-0004"));
    logs.write("T-0005", &[("local_manager", created()), ("local_member", linked(URL))])?;
    match Index::of(&logs.store)?.task_of(URL) {
        Err(IndexError::Shared { tasks, .. }) => assert_eq!(tasks, ["T-0004", "T-0005"]),
        other => panic!("not refused: {other:?}"),
    }
    Ok(())
}

/// The tasks citing an id: a `P-`, `D-`, `M-` or `T-` id standing alone in any line, one of a kind this version
/// skips included, open task or closed. An id after a line break, a tab or a control character the log writes as an
/// escape stands alone too, and one after a written backslash and `n` does not. Red when the raw line is scanned.
#[test]
fn the_tasks_citing_an_id_are_found_by_any_line() -> Outcome {
    let logs = readers()?;
    logs.write(
        "T-0001",
        &[(
            "local_manager",
            noted("triage", "per P-0002 and M-74154; not XP-0001, T-0311x or D-"),
        )],
    )?;
    let escaped = "findings:\nP-0004 says\tP-0005 and\u{1}P-0006; not a\\nP-0007";
    logs.write(
        "T-0004",
        &[
            ("local_manager", created()),
            ("local_manager", noted("triage", escaped)),
        ],
    )?;
    logs.add(
        "T-0003",
        "{\"v\": 1, \"kind\": \"a-kind-to-come\", \"at\": \"x\", \"session\": \"s\", \"why\": \"P-0002\", \"refs\": [1, null, \"D-0031\"]}\n",
    )?;
    let index = Index::of(&logs.store)?;
    assert_eq!(ids(index.citing("P-0002")), ["T-0001", "T-0003"]);
    assert_eq!(ids(index.citing("M-74154")), ["T-0001"]);
    assert_eq!(ids(index.citing("D-0031")), ["T-0003"]);
    for id in ["P-0004", "P-0005", "P-0006"] {
        assert_eq!(ids(index.citing(id)), ["T-0004"], "{id}");
    }
    for none in ["P-0001", "T-0071", "D-", "P-064", "P-0007"] {
        assert_eq!(ids(index.citing(none)), Vec::<&str>::new(), "{none}");
    }
    Ok(())
}

/// test_a_closed_log_with_a_line_the_load_refuses_gates_its_names, and
/// test_a_closed_log_broken_only_in_a_value_is_gated_once_a_reader_builds_it: the index folds every log, so a log
/// broken in a value gates its names from the start.
#[test]
fn a_log_that_does_not_load_gates_the_names_it_holds() -> Outcome {
    let bad = [
        "{not json",
        r#"{"v":1,"at":"x","kind":["pr"],"session":"s"}"#,
        r#"{"v": 1, "at": "x", "kind": "verdict", "session": "s", "subject": "route", "role": "developer", "decision": "maybe"}"#,
    ];
    for line in bad {
        let logs = readers()?;
        logs.add("T-0003", &format!("{line}\n"))?;
        let index = Index::of(&logs.store)?;
        assert_eq!(index.broken().keys().collect::<Vec<_>>(), ["T-0003"], "{line}");
        let refused = index.memberships(&logs.store, "member");
        assert!(refused.is_ok(), "T-0003 does not name the member: {line}");
        logs.add("T-0003", "{\"v\": 1, \"kind\": \"assigned\", \"name\": \"member\"}\n")?;
        let index = Index::of(&logs.store)?;
        match index.memberships(&logs.store, "member") {
            Err(IndexError::Unreadable(said)) => assert!(said.contains("T-0003/events.jsonl"), "{said}"),
            other => panic!("not refused: {other:?}"),
        }
        assert_eq!(index.task_of(URL)?.map(|task| task.id.as_str()), Some("T-0002"));
    }
    Ok(())
}

/// A broken log gates a name whichever way its line escapes it: a quote or a backslash escaped, and a character past
/// ASCII written as it is or as a `\u` escape.
#[test]
fn a_log_that_does_not_load_gates_a_name_it_escapes() -> Outcome {
    for (name, spelt) in [
        ("o\"brien", r#""o\"brien""#),
        ("back\\slash", r#""back\\slash""#),
        ("zoë", "\"zoë\""),
        ("zoë", r#""zoë""#),
    ] {
        let logs = readers()?;
        logs.add(
            "T-0003",
            &format!("{{not json\n{{\"v\": 1, \"kind\": \"assigned\", \"name\": {spelt}}}\n"),
        )?;
        let index = Index::of(&logs.store)?;
        let refused = index.memberships(&logs.store, name);
        assert!(
            matches!(refused, Err(IndexError::Unreadable(_))),
            "{spelt}: {refused:?}"
        );
    }
    Ok(())
}

/// test_a_write_in_progress_is_scanned_once: a line cut short is read once its write ends, and once.
#[test]
fn a_line_cut_short_is_read_once_its_write_ends() -> Outcome {
    let logs = readers()?;
    let mut index = Index::of(&logs.store)?;
    let line = Event {
        at: AT.parse()?,
        session: "local_member".into(),
        body: linked("https://github.com/ada/company/pull/11"),
    }
    .to_json()?;
    let (head, tail) = line.split_at(line.len() / 2);
    logs.add("T-0001", head)?;
    logs.updated(&mut index, "T-0001")?;
    assert!(index.task_of("https://github.com/ada/company/pull/11")?.is_none());
    assert_eq!(
        (ids(index.open()), index.broken().len()),
        (vec!["T-0001"], 0),
        "a write in progress breaks nothing"
    );
    logs.add("T-0001", &format!("{tail}\n"))?;
    logs.updated(&mut index, "T-0001")?;
    let task = index
        .task_of("https://github.com/ada/company/pull/11")?
        .ok_or("linked")?;
    assert_eq!(task.prs.len(), 1);
    Ok(())
}

/// A log written over is folded again: replaced by a rename, as git and a write by rename replace it; cut shorter; or
/// its last line read changed in place.
#[test]
fn a_log_written_over_is_folded_again() -> Outcome {
    let logs = readers()?;
    let mut index = Index::of(&logs.store)?;
    let log = logs.root.join("T-0002").join("events.jsonl");
    let text = fs::read_to_string(&log)?;
    let renamed = logs.root.join("T-0002").join("events.jsonl.new");
    fs::write(&renamed, text.replace("company/pull/9", "company/pull/8"))?;
    fs::rename(&renamed, &log)?;
    logs.updated(&mut index, "T-0002")?;
    assert!(index.task_of(URL)?.is_none());
    let first = text.lines().next().map(|line| format!("{line}\n")).unwrap_or_default();
    OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(&log)?
        .write_all(first.as_bytes())?;
    logs.updated(&mut index, "T-0002")?;
    assert_eq!(ids(index.open()), ["T-0001", "T-0002"]);
    let retitled = first.replace("\"Scan\"", "\"Scam\"");
    OpenOptions::new()
        .write(true)
        .open(&log)?
        .write_all(retitled.as_bytes())?;
    logs.updated(&mut index, "T-0002")?;
    assert_eq!(
        index
            .tasks()
            .find(|task| task.id == "T-0002")
            .map(|task| task.title.as_str()),
        Some("Scam")
    );
    fs::remove_dir_all(logs.root.join("T-0002"))?;
    logs.updated(&mut index, "T-0002")?;
    assert_eq!(ids(index.tasks()), ["T-0001", "T-0003"]);
    Ok(())
}

/// A last line holding bytes that are no UTF-8 inside a string folds, and the index reads on from where its bytes end
/// on disk: their text, each such byte three bytes of U+FFFD, is longer.
#[test]
fn a_last_line_with_bytes_that_are_no_utf8_is_read_on_from_its_end() -> Outcome {
    let logs = Logs::open()?;
    let line = |who: &str, body: Body, bad: usize| -> Result<Vec<u8>, Box<dyn Error>> {
        let event = Event {
            at: AT.parse()?,
            session: who.into(),
            body,
        };
        let text = event.to_json()?.replace("BAD", &"\u{1}".repeat(bad));
        let mut data: Vec<u8> = text.bytes().map(|byte| if byte == 1 { 0xFF } else { byte }).collect();
        data.push(b'\n');
        Ok(data)
    };
    let scan = Created {
        title: "Scan BAD".into(),
        repos: vec![REPO.into()],
    };
    logs.add_bytes("T-0001", &line("local_manager", scan.into(), 1)?)?;
    let mut index = Index::of(&logs.store)?;
    logs.write("T-0001", &[("local_manager", step("triage"))])?;
    logs.updated(&mut index, "T-0001")?;
    logs.add_bytes("T-0001", &line("local_manager", noted("execution", "BAD"), 600)?)?;
    logs.updated(&mut index, "T-0001")?;
    logs.write("T-0001", &[("local_member", linked(URL))])?;
    logs.updated(&mut index, "T-0001")?;
    assert_eq!(index.task_of(URL)?.map(|task| task.id.as_str()), Some("T-0001"));
    Ok(())
}

/// A line that breaks a log after one of a kind this version skips is named as a whole fold names it: by the event's
/// number among the events read, not the line's.
#[test]
fn a_log_broken_by_a_new_line_is_named_as_a_whole_fold_names_it() -> Outcome {
    let logs = readers()?;
    let mut index = Index::of(&logs.store)?;
    logs.add(
        "T-0001",
        "{\"v\": 1, \"kind\": \"a-kind-to-come\", \"at\": \"x\", \"session\": \"s\"}\n",
    )?;
    logs.updated(&mut index, "T-0001")?;
    logs.write("T-0001", &[("local_manager", step("nowhere"))])?;
    logs.updated(&mut index, "T-0001")?;
    let said = index.broken().get("T-0001").ok_or("broken")?;
    assert!(said.contains("T-0001/events.jsonl: event 4:"), "{said}");
    Ok(())
}

/// A line of a kind this version does not know, as an older co meets a newer one's, leaves its task as it was: the
/// events before and after it count. Break: refuse a line of an unknown kind.
#[test]
fn a_kind_to_come_leaves_its_task_readable() -> Outcome {
    let logs = readers()?;
    let before = Index::of(&logs.store)?;
    logs.add(
        "T-0001",
        &format!("{{\"v\":1,\"at\":\"{AT}\",\"kind\":\"a-kind-to-come\",\"session\":\"s\",\"to\":\"now\"}}\n"),
    )?;
    let after = Index::of(&logs.store)?;
    assert!(after.broken().is_empty(), "{:?}", after.broken());
    assert!(before.tasks().eq(after.tasks()));
    logs.write("T-0001", &[("local_manager", step("done"))])?;
    let closed = Index::of(&logs.store)?;
    assert!(closed.tasks().any(|task| task.id == "T-0001" && !task.open()));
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

/// After appends of every kind the lookups read, the index kept from offsets equals a whole fold, and its
/// role holders include the four standing members who hold another role on a task than the roster gives them.
#[test]
fn the_index_kept_from_offsets_equals_a_whole_fold_after_any_appends() -> Outcome {
    let logs = readers()?;
    let mut index = Index::of(&logs.store)?;
    let cross = [
        ("developer", "local_rev-1"),
        ("developer", "local_rev-2"),
        ("architect", "local_perf-1"),
        ("developer", "local_rel-1"),
    ];
    for (role, member) in cross {
        logs.write("T-0001", &[("local_manager", assigned(role, member))])?;
        logs.updated(&mut index, "T-0001")?;
    }
    logs.write("T-0003", &[("local_manager", assigned("developer", "local_closed"))])?;
    logs.updated(&mut index, "T-0003")?;
    let developers: Vec<Holder<'_>> = index.holders("developer").collect();
    let members: Vec<(&str, Option<&str>)> = developers.iter().map(|holder| (holder.member, holder.name)).collect();
    assert_eq!(
        members,
        [
            ("local_member", Some("member")),
            ("local_rev-1", Some("rev-1")),
            ("local_rev-2", Some("rev-2")),
            ("local_rel-1", Some("rel-1"))
        ]
    );
    assert_eq!(
        index
            .holders("architect")
            .map(|holder| (holder.task, holder.member))
            .collect::<Vec<_>>(),
        [("T-0001", "local_perf-1")]
    );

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
        index.update(&logs.store, "T-0006")?;
        logs.updated(&mut index, task)?;
    }
    assert!(index.tasks().count() >= 3, "the appends left tasks that load");
    assert!(
        index.broken().contains_key("T-0006"),
        "a step no task takes breaks its log"
    );
    Ok(())
}

/// The daemon's socket in one process: each ask goes through the handler's JSON, as a line on the socket would.
struct InProcess<'l>(&'l Lookups);

impl Daemon for InProcess<'_> {
    fn ask_line(&self, route: &str, ask: &RawValue, _deadline: Duration) -> Result<Box<RawValue>, Unanswered> {
        let caller = Caller { pid: 1, pid_version: 1 };
        Ok(to_raw_value(&self.0.handle(&caller, route, ask))?)
    }
}

impl Logs {
    /// The daemon's handler over a store of the same folder.
    fn lookups(&self) -> Result<Lookups, Box<dyn Error>> {
        Ok(Lookups::new(Arc::new(Store::folder(&self.root)))?)
    }
}

/// A lookup asked as a command asks the daemon.
trait Asked {
    fn ask(&self, lookup: &Lookup) -> Result<Found, Unanswered>;
}

impl Asked for Lookups {
    fn ask(&self, lookup: &Lookup) -> Result<Found, Unanswered> {
        daemon::ask::<LookupRoute>(&InProcess(self), lookup, Duration::from_secs(1))
    }
}

fn task_ids(ids: &[&str]) -> Result<Vec<TaskId>, IdError> {
    ids.iter().map(|id| id.parse()).collect()
}

/// Each lookup answers over the socket's JSON, an open linking task before a closed
/// one, holders by name with the manager's session as `manager`, and memberships of open tasks by name.
#[test]
fn each_lookup_is_answered_from_the_index() -> Outcome {
    let logs = readers()?;
    logs.write(
        "T-0001",
        &[
            ("local_manager", noted("triage", "per P-0002")),
            ("local_manager", assigned("developer", "local_rev-1")),
        ],
    )?;
    logs.write("T-0003", &[("local_manager", noted("done", "per P-0002"))])?;
    let odd = Assigned {
        role: "reviewer".into(),
        member: "local_odd".into(),
        name: "../odd".into(),
        repo: None,
        reviews: String::new(),
    };
    logs.write("T-0004", &[("local_manager", created()), ("local_manager", odd.into())])?;
    let lookups = logs.lookups()?;
    assert_eq!(
        lookups.ask(&Lookup::TaskOf(URL.parse()?))?,
        Found::Task(Some("T-0002".parse::<TaskId>()?))
    );
    assert_eq!(
        lookups.ask(&Lookup::TaskOf("https://github.com/ada/company/pull/10".parse()?))?,
        Found::Task(None)
    );
    let names = |names: &[&str]| Found::Members(names.iter().map(|name| member_name(name)).collect());
    assert_eq!(
        lookups.ask(&Lookup::Holders("developer".into()))?,
        names(&["member", "rev-1"])
    );
    assert_eq!(lookups.ask(&Lookup::Holders("manager".into()))?, names(&["manager"]));
    assert_eq!(
        lookups.ask(&Lookup::Holders("reviewer".into()))?,
        names(&["local_odd"]),
        "a holder whose name is no name goes by its session"
    );
    assert_eq!(lookups.ask(&Lookup::Holders("architect".into()))?, names(&[]));
    assert_eq!(
        lookups.ask(&Lookup::Citing("P-0002".into()))?,
        Found::Tasks(task_ids(&["T-0001", "T-0003"])?)
    );
    assert_eq!(
        lookups.ask(&Lookup::Memberships(member_name("member")))?,
        Found::Memberships(vec![Membership {
            task: "T-0001".parse::<TaskId>()?,
            role: "developer".into(),
        }])
    );
    Ok(())
}

/// A member holding a role in two open tasks is named once; one assigned with no name is left out, since a role's
/// holders are reached by name.
#[test]
fn a_holder_on_two_tasks_is_named_once() -> Outcome {
    let logs = readers()?;
    let nameless = Assigned {
        role: "developer".into(),
        member: "local_nameless".into(),
        name: String::new(),
        repo: None,
        reviews: String::new(),
    };
    logs.write(
        "T-0004",
        &[
            ("local_manager", created()),
            ("local_manager", assigned("developer", "local_member")),
            ("local_manager", nameless.into()),
        ],
    )?;
    let found = logs.lookups()?.ask(&Lookup::Holders("developer".into()))?;
    assert_eq!(found, Found::Members(vec![member_name("member")]));
    Ok(())
}

/// What the handler refuses, each with the reason the member reads: two open tasks linking one PR, a cited id of no
/// kind a log cites, a log that does not load naming the member, an ask that is no lookup, and another crate's route.
#[test]
fn the_handler_refuses_with_its_reason() -> Outcome {
    let logs = readers()?;
    for task in ["T-0004", "T-0005"] {
        logs.write(task, &[("local_manager", created()), ("local_member", linked(URL))])?;
    }
    let lookups = logs.lookups()?;
    let refused = |lookup: Lookup| match lookups.ask(&lookup) {
        Err(Unanswered::Refused(said)) => Ok(said),
        other => Err(format!("not refused: {other:?}")),
    };
    let said = refused(Lookup::TaskOf(URL.parse()?))?;
    assert!(said.contains("T-0004, T-0005"), "{said}");
    for id in ["X-0001", "P-", "P0644", "PD-1", "P-06a"] {
        let said = refused(Lookup::Citing(id.into()))?;
        assert!(said.contains("is no P-, D-, M- or T- id"), "{id}: {said}");
    }
    logs.add("T-0003", "{not json\n{\"v\": 1, \"name\": \"member\"}\n")?;
    let said = match logs.lookups()?.ask(&Lookup::Memberships(member_name("member"))) {
        Err(Unanswered::Refused(said)) => said,
        other => return Err(format!("not refused: {other:?}").into()),
    };
    assert!(said.contains("T-0003/events.jsonl"), "{said}");
    let caller = Caller { pid: 1, pid_version: 1 };
    let garbled = RawValue::from_string(r#"{"task_of": "not a link"}"#.to_owned())?;
    let garbled = lookups.handle(&caller, "store.lookup", &garbled);
    assert!(matches!(garbled, daemon::Reply::Refused(said) if said.starts_with("no store.lookup ask: ")));
    assert_eq!(lookups.routes(), ["store.lookup"]);
    Ok(())
}

/// The daemon's `changed` takes a log's new lines in: a link appended to an open task is found from then on.
#[test]
fn a_change_the_daemon_reports_is_answered_from_then_on() -> Outcome {
    let logs = readers()?;
    let lookups = logs.lookups()?;
    let pr: co_core::PullRequestRef = "https://github.com/ada/company/pull/11".parse()?;
    assert_eq!(lookups.ask(&Lookup::TaskOf(pr.clone()))?, Found::Task(None));
    logs.write("T-0001", &[("local_member", linked(&pr.to_string()))])?;
    assert_eq!(
        lookups.ask(&Lookup::TaskOf(pr.clone()))?,
        Found::Task(None),
        "not reported yet"
    );
    lookups.changed(&"T-0001".parse::<TaskId>()?)?;
    assert_eq!(
        lookups.ask(&Lookup::TaskOf(pr))?,
        Found::Task(Some("T-0001".parse::<TaskId>()?))
    );
    Ok(())
}
