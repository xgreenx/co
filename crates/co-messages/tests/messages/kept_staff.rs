//! The staff the daemon keeps between asks: after any write to a task log or the roster, its next ask names the same
//! members as a read of the whole store, reading again only the logs the write landed; and the closed tasks each member
//! still owes a lessons row on, each table read only when it changed and only while a member it holds no row of asks.

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions, Permissions};
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use co_core::{Assigned, At, Body, Clock, Created, Event, LessonsOwed, StepTaken, SystemClock, Unassigned};
use co_messages::members::{KeptStaff, Staff};
use co_messages::queue::Owing;
use co_store::index::Index;
use co_store::roster::{Roster, Session};
use co_store::store::{Store, StoreError};
use co_store::task::Task;
use tempfile::TempDir;

const AT: &str = "2026-12-18T06:00:00+00:00";
/// How long an ask of the members may take while another ask holds the staff: far past a look at a few logs.
const ANSWER: Duration = Duration::from_secs(10);

/// A plain folder of task logs and a roster, each line appended by a co write unless a test puts it there by hand.
struct Logs {
    root: PathBuf,
    store: Arc<Store>,
    _home: TempDir,
}

impl Logs {
    fn open() -> Logs {
        let home = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let root = home.path().join("tasks");
        fs::create_dir_all(&root).unwrap_or_else(|e| panic!("{e}"));
        Logs {
            store: Arc::new(Store::folder(&root)),
            root,
            _home: home,
        }
    }

    /// `line` appended to `folder`'s log by a write of the store.
    fn append(&self, folder: &str, line: &str) {
        self.store
            .log(folder, "test", |_| Ok::<_, StoreError>(vec![line.to_owned()]))
            .unwrap_or_else(|e| panic!("{e}"));
    }

    /// `line` and its end appended to `folder`'s log outside the store's writes, as an edit by hand appends it.
    fn by_hand(&self, folder: &str, line: &str) {
        let folder = self.root.join(folder);
        fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(folder.join("events.jsonl"))
            .unwrap_or_else(|e| panic!("{e}"));
        writeln!(log, "{line}").unwrap_or_else(|e| panic!("{e}"));
    }

    /// `body` appended to `task`'s log, by the lead.
    fn event(&self, task: &str, body: Body) {
        self.append(task, &Logs::line(body));
    }

    /// `body` as the lead's line of a task log.
    fn line(body: Body) -> String {
        let event = Event {
            at: AT.parse().unwrap_or_else(|e| panic!("{e}")),
            session: "local_lead".into(),
            body,
        };
        event.to_json().unwrap_or_else(|e| panic!("{e}"))
    }

    /// A task opened, with `member` on it as a developer.
    fn task(&self, task: &str, member: &str) {
        let created: Body = Created {
            title: "Kept".into(),
            repos: Vec::new(),
        }
        .into();
        self.event(task, created);
        self.assign(task, member);
    }

    fn assign(&self, task: &str, member: &str) {
        self.event(task, Logs::assigned(member));
    }

    /// `member` on a task as a developer.
    fn assigned(member: &str) -> Body {
        Assigned {
            role: "developer".into(),
            member: member.into(),
            name: member.trim_start_matches("local_").into(),
            repo: None,
            reviews: String::new(),
        }
        .into()
    }

    /// The members `kept` names now, checked equal to a read of the whole store.
    fn names(&self, kept: &KeptStaff) -> Vec<String> {
        let now: At = SystemClock.now().into();
        let reach = kept.reach(now).unwrap_or_else(|e| panic!("{e}"));
        let whole = self.store.reach(now).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(reach.directory, whole.directory);
        reach.directory.names.keys().cloned().collect()
    }

    /// The members `kept` names now.
    fn named(kept: &KeptStaff) -> Vec<String> {
        let reach = kept.reach(SystemClock.now().into()).unwrap_or_else(|e| panic!("{e}"));
        reach.directory.names.keys().cloned().collect()
    }

    /// Whether `kept` takes an ask of `session` now.
    fn hears(&self, kept: &KeptStaff, session: &str) -> bool {
        let session = Session {
            id: session.to_owned(),
            claude: None,
        };
        let reach = kept.reach(SystemClock.now().into()).unwrap_or_else(|e| panic!("{e}"));
        reach.asking(&session).is_ok()
    }

    /// What `kept` reads now: its tasks and the sessions its roster fired.
    fn read(&self, kept: &KeptStaff) -> (Vec<Task>, BTreeSet<String>) {
        kept.read(|index, roster| (index.tasks().cloned().collect(), roster.fired.clone()))
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// The same, read from the whole store.
    fn whole(&self) -> (Vec<Task>, BTreeSet<String>) {
        let index = Index::of(&self.store).unwrap_or_else(|e| panic!("{e}"));
        let roster = Roster::of(&self.store).unwrap_or_else(|e| panic!("{e}"));
        (index.tasks().cloned().collect(), roster.fired)
    }

    /// `name` fired from the standing staff.
    fn fire(&self, name: &str) {
        self.append(
            "staff",
            &format!(r#"{{"v": 1, "kind": "fired", "at": "{AT}", "name": "{name}"}}"#),
        );
    }

    /// `member` made a manager of `task`, as the owner's line by hand makes one.
    fn manage(&self, task: &str, member: &str) {
        let assigned = Assigned {
            role: "manager".into(),
            member: member.into(),
            name: "manager".into(),
            repo: None,
            reviews: String::new(),
        };
        self.event(task, assigned.into());
    }

    /// `task` closed, leaving each of `owed` owing a lessons row.
    fn close(&self, task: &str, owed: &[&str]) {
        let owed = LessonsOwed {
            members: owed.iter().map(|member| (*member).to_owned()).collect(),
        };
        self.event(task, owed.into());
        self.step(task, "done");
    }

    fn step(&self, task: &str, step: &str) {
        let taken = StepTaken {
            step: step.into(),
            note: String::new(),
        };
        self.event(task, taken.into());
    }

    /// `rows` appended to `task`'s lessons table, under its header when the file is new, as `co lessons` appends them.
    fn lessons(&self, task: &str, rows: &str) {
        let path = self.root.join(task).join("lessons.md");
        let header = match path.exists() {
            true => "",
            false => {
                "| role | member | trigger | lesson | evidence | date | curator |\n|---|---|---|---|---|---|---|\n"
            }
        };
        let mut table = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .unwrap_or_else(|e| panic!("{e}"));
        write!(table, "{header}{rows}").unwrap_or_else(|e| panic!("{e}"));
    }

    /// The closed tasks `kept` says `member` owes a row on, or its refusal as the member reads it.
    fn owed(&self, kept: &KeptStaff, member: &str) -> Result<Vec<String>, String> {
        let tasks = kept.lessons(member).map_err(|e| e.to_string())?;
        Ok(tasks.iter().map(ToString::to_string).collect())
    }

    /// `session` hired onto the standing staff as `name`.
    fn hire(&self, session: &str, name: &str) {
        self.append(
            "staff",
            &format!(
                r#"{{"v": 1, "kind": "hired", "at": "{AT}", "session": "{session}", "name": "{name}", "role": "developer"}}"#
            ),
        );
    }
}

/// Break: `KeptStaff::members` that reads no task the journal names; the member the write to T-0001 assigns is missed.
#[test]
fn a_member_any_write_adds_after_an_ask_counts_at_the_next() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.hire("local_lead", "lead-1");
    let kept = KeptStaff::of(Arc::clone(&logs.store));
    assert_eq!(logs.names(&kept), ["local_dev", "local_lead"]);

    logs.assign("T-0001", "local_new");
    assert_eq!(logs.names(&kept), ["local_dev", "local_lead", "local_new"]);

    logs.task("T-0002", "local_third");
    assert_eq!(
        logs.names(&kept),
        ["local_dev", "local_lead", "local_new", "local_third"]
    );

    logs.hire("local_hired", "dev-9");
    assert_eq!(
        logs.names(&kept),
        ["local_dev", "local_hired", "local_lead", "local_new", "local_third"]
    );
}

/// Rescan: an ask after a write reads again the log the write landed and no other, so a line put into another log by
/// hand counts only at a read of every log, as a daemon's start makes. Break: read every log once the journal names a
/// write, and the member put by hand into T-0002 is named at once.
#[test]
fn an_ask_after_a_write_reads_only_the_log_it_landed() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.task("T-0002", "local_peer");
    let kept = KeptStaff::of(Arc::clone(&logs.store));
    assert_eq!(logs.names(&kept), ["local_dev", "local_lead", "local_peer"]);

    logs.by_hand("T-0002", &Logs::line(Logs::assigned("local_hand")));
    logs.assign("T-0001", "local_new");

    assert_eq!(
        Logs::named(&kept),
        ["local_dev", "local_lead", "local_new", "local_peer"]
    );
    let started = KeptStaff::of(Arc::clone(&logs.store));
    assert_eq!(
        logs.names(&started),
        ["local_dev", "local_hand", "local_lead", "local_new", "local_peer"]
    );
}

/// A read takes the tasks and the roster any write left, and the members asked after it count that write too: both
/// read one fold. Break: `KeptStaff::read` without the refresh, and the assign after its first read is missed; a
/// roster read again there that keeps the members built before it, and the fired member is still named.
#[test]
fn a_read_takes_the_tasks_and_roster_any_write_left_and_the_members_after_it_agree() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.hire("local_lead", "lead-1");
    logs.hire("local_hired", "dev-9");
    let kept = KeptStaff::of(Arc::clone(&logs.store));
    assert_eq!(logs.read(&kept), logs.whole());
    assert_eq!(logs.names(&kept), ["local_dev", "local_hired", "local_lead"]);

    logs.assign("T-0001", "local_new");
    assert_eq!(logs.read(&kept), logs.whole());
    assert_eq!(
        logs.names(&kept),
        ["local_dev", "local_hired", "local_lead", "local_new"]
    );

    logs.fire("dev-9");
    let read = logs.read(&kept);
    assert_eq!(read.1, BTreeSet::from(["local_hired".to_owned()]));
    assert_eq!(read, logs.whole());
    assert_eq!(logs.names(&kept), ["local_dev", "local_lead", "local_new"]);
}

/// A developer of an open task is heard until the staff log fires it or hires another under its name, and again once
/// hired anew. Break: members built from the tasks alone, and the fired developer is still heard.
#[test]
fn a_task_s_developer_is_heard_only_while_it_has_not_left_the_staff() {
    let logs = Logs::open();
    logs.task("T-0001", "local_old");
    logs.hire("local_old", "dev-1");
    let kept = KeptStaff::of(Arc::clone(&logs.store));
    assert!(logs.hears(&kept, "local_old"));

    logs.fire("dev-1");
    assert!(!logs.hears(&kept, "local_old"));

    logs.hire("local_old", "dev-1");
    assert!(logs.hears(&kept, "local_old"));

    logs.hire("local_new", "dev-1");
    assert!(!logs.hears(&kept, "local_old"));
    assert!(logs.hears(&kept, "local_new"));
}

/// A closed task holds each member its close left owing a row until that member's own row is in: one member's
/// row clears its item and not another's, a member the close did not name is held by nothing, and a reopened task
/// holds nobody. Break: clear a task's items once any row is in, and the peer's item goes with the developer's row.
#[test]
fn a_closed_task_holds_each_member_it_left_owing_until_its_own_row_is_in() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.assign("T-0001", "local_peer");
    logs.assign("T-0001", "local_other");
    logs.close("T-0001", &["local_dev", "local_peer"]);
    let kept = KeptStaff::of(Arc::clone(&logs.store));
    let held = Ok(vec!["T-0001".to_owned()]);
    assert_eq!(logs.owed(&kept, "local_dev"), held);
    assert_eq!(logs.owed(&kept, "local_peer"), held);
    assert_eq!(logs.owed(&kept, "local_other"), Ok(Vec::new()));
    logs.lessons("T-0001", "| developer | dev | | none | | 2026-12-18 | |\n");
    assert_eq!(logs.owed(&kept, "local_dev"), Ok(Vec::new()));
    assert_eq!(logs.owed(&kept, "local_peer"), held);
    logs.step("T-0001", "execution");
    assert_eq!(logs.owed(&kept, "local_peer"), Ok(Vec::new()));
}

/// Each ask is bounded: a member whose row a read found is not read for again, and a table whose file is
/// unchanged is not read again, so neither touches a table the daemon can no longer read; a changed one is read, and
/// when that read fails the ask is refused naming the file and quoting none of it. Break: read the table at every ask,
/// and the unchanged unreadable one refuses; quote the table in the refusal, and the planted row shows.
#[test]
fn a_row_found_or_a_table_unchanged_costs_no_read_and_a_failed_read_names_the_file_alone() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.assign("T-0001", "local_peer");
    logs.close("T-0001", &["local_dev", "local_peer"]);
    logs.lessons("T-0001", "| developer | dev | | none | | 2026-12-18 | |\n");
    let kept = KeptStaff::of(Arc::clone(&logs.store));
    let held = Ok(vec!["T-0001".to_owned()]);
    assert_eq!(logs.owed(&kept, "local_dev"), Ok(Vec::new()));
    assert_eq!(logs.owed(&kept, "local_peer"), held);

    let table = logs.root.join("T-0001").join("lessons.md");
    fs::set_permissions(&table, Permissions::from_mode(0o200)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(logs.owed(&kept, "local_dev"), Ok(Vec::new()));
    assert_eq!(logs.owed(&kept, "local_peer"), held);

    logs.lessons(
        "T-0001",
        "| developer | peer | planted | Keep the planted words. | | 2026-12-18 | |\n",
    );
    let refused = logs.owed(&kept, "local_peer").expect_err("an unreadable table");
    assert!(
        refused.contains(&table.display().to_string()) && !refused.contains("planted"),
        "{refused}"
    );
    assert_eq!(logs.owed(&kept, "local_dev"), Ok(Vec::new()));

    fs::set_permissions(&table, Permissions::from_mode(0o644)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(logs.owed(&kept, "local_peer"), Ok(Vec::new()));
}

/// A closed task's owed row handed to a new manager session holds that session as it held the
/// old one, the table unchanged since the old one's ask, and holds the old one no more. Break: keep each table's
/// members lacking a row from its last read, and the new session, assigned after it, is held by nothing.
#[test]
fn a_row_handed_to_a_new_manager_holds_it_as_it_held_the_old_one() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.manage("T-0001", "local_old");
    logs.close("T-0001", &["local_old"]);
    let kept = KeptStaff::of(Arc::clone(&logs.store));
    let held = Ok(vec!["T-0001".to_owned()]);
    assert_eq!(logs.owed(&kept, "local_old"), held);
    logs.manage("T-0001", "local_new");
    let unassigned = Unassigned {
        member: "local_old".into(),
    };
    logs.event("T-0001", unassigned.into());
    let owed = LessonsOwed {
        members: vec!["local_new".into()],
    };
    logs.event("T-0001", owed.into());
    assert_eq!(logs.owed(&kept, "local_new"), held);
    assert_eq!(logs.owed(&kept, "local_old"), Ok(Vec::new()));
}

/// Break: `KeptStaff::members` that waits for the staff's lock: the ask while another ask reads the store answers only
/// once that read lets go.
#[test]
fn an_ask_while_another_reads_the_store_takes_the_last_read() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    let kept = Arc::new(KeptStaff::of(Arc::clone(&logs.store)));
    assert_eq!(logs.names(&kept), ["local_dev", "local_lead"]);
    logs.assign("T-0001", "local_new");

    let (holding, held) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let reader = {
        let kept = Arc::clone(&kept);
        thread::spawn(move || {
            kept.read(|_, _| {
                holding.send(()).unwrap_or_else(|e| panic!("{e}"));
                released.recv().unwrap_or_else(|e| panic!("{e}"));
            })
        })
    };
    held.recv().unwrap_or_else(|e| panic!("{e}"));
    let (answering, answer) = mpsc::channel();
    let asker = {
        let kept = Arc::clone(&kept);
        thread::spawn(move || {
            let members = kept.members().unwrap_or_else(|e| panic!("{e}")).directory;
            answering
                .send(members.names.keys().cloned().collect::<Vec<String>>())
                .ok();
        })
    };
    let names = answer
        .recv_timeout(ANSWER)
        .unwrap_or_else(|e| panic!("the ask waited for the read that held the staff: {e}"));
    assert_eq!(names, ["local_dev", "local_lead"]);

    release.send(()).unwrap_or_else(|e| panic!("{e}"));
    reader
        .join()
        .unwrap_or_else(|_| panic!("the read panicked"))
        .unwrap_or_else(|e| panic!("{e}"));
    asker.join().unwrap_or_else(|_| panic!("the ask panicked"));
    assert_eq!(logs.names(&kept), ["local_dev", "local_lead", "local_new"]);
}
