//! The staff the daemon keeps between asks: after any write to a task log or the roster, its next ask names the same
//! members as a read of the whole store, reading again only the logs the write landed; and the closed tasks each member
//! still owes its answer on.

use std::{
    collections::BTreeSet,
    fs::{
        self,
        OpenOptions,
        Permissions,
    },
    io::Write as _,
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
    slice,
    sync::{
        Arc,
        mpsc,
    },
    thread,
    time::Duration,
};

use co_core::{
    Assigned,
    At,
    Blocker,
    Body,
    Build,
    ChangeName,
    CompanySession,
    Created,
    Decision,
    Event,
    Learned,
    LearnedOwed,
    PrLinked,
    PrRow,
    PrSettled,
    PrState,
    PullRequestRef,
    Repo,
    Resolved,
    RowCancelled,
    Sha,
    StaffLimits,
    StepTaken,
    TakeSaid,
    Taken,
    Unassigned,
    Verdict,
    WordId,
    company::OWNER_WORD,
};
use co_fixtures::{
    assert_alike,
    settings::settings,
    staff::{
        fired,
        hired,
    },
    tasks::{
        numbered,
        subject,
        verdict_of,
    },
};
use co_ledger::{
    Reminders,
    reminders::Look,
};
use co_messages::{
    envelope::Asking,
    members::{
        KeptBlockers,
        KeptStaff,
        Staff,
        Standing,
    },
    messages::{
        mailroom::{
            History,
            Mailroom,
            Runners,
        },
        room::Room,
    },
    msg::{
        awaited::Blockers as _,
        runs::{
            Runs,
            Sitting,
        },
        traffic::Works as _,
    },
    queue::Owing,
    word::{
        CommentReader,
        NoPiece,
    },
};
use co_store::{
    action::Action,
    log::LogRow as _,
    roster::{
        self,
        Answers,
        Began,
        Change,
        Holds,
        Rest,
        Roster,
        Session,
    },
    settings::SettingsSet,
    store::{
        JOURNAL,
        Store,
        StoreError,
    },
    task::Task,
};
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
            .log(folder, "test", |_| {
                Ok::<_, StoreError>(vec![line.to_owned()])
            })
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
        Logs::by_the_lead(body)
            .to_json()
            .unwrap_or_else(|e| panic!("{e}"))
    }

    fn by_the_lead(body: Body) -> Event {
        Event {
            at: AT.parse().unwrap_or_else(|e| panic!("{e}")),
            session: "local_lead".into(),
            body,
        }
    }

    /// A task opened, with `member` on it as a developer.
    fn task(&self, task: &str, member: &str) {
        let created: Body = Created {
            title: "Kept".into(),
            repos: Vec::new(),
            differs: None,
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
        let reach = kept.reach().unwrap_or_else(|e| panic!("{e}"));
        let whole = Store::folder(self.store.root());
        let whole = whole.reach().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(reach.directory, whole.directory);
        reach.directory.names.keys().cloned().collect()
    }

    /// Whether `kept` takes an ask of `session` now.
    fn hears(&self, kept: &KeptStaff, session: &str) -> bool {
        let session = Session {
            id: session.to_owned(),
            claude: None,
        };
        let reach = kept.reach().unwrap_or_else(|e| panic!("{e}"));
        reach.asking(&session).is_ok()
    }

    /// What `kept` reads now: its tasks and the sessions its roster fired.
    fn read(&self, kept: &KeptStaff) -> (Vec<Task>, BTreeSet<String>) {
        kept.read(|index, roster| {
            (index.tasks().cloned().collect(), roster.fired.clone())
        })
        .unwrap_or_else(|e| panic!("{e}"))
    }

    /// The same, read from the whole store.
    fn whole(&self) -> (Vec<Task>, BTreeSet<String>) {
        let index = Store::folder(&self.root)
            .index()
            .unwrap_or_else(|e| panic!("{e}"));
        let roster = Roster::of(&*self.store).unwrap_or_else(|e| panic!("{e}"));
        (index.tasks().cloned().collect(), roster.fired)
    }

    /// `name` fired from the standing staff.
    fn fire(&self, name: &str) {
        self.append("staff", &fired(AT, name));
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

    /// The open row `row` of `task` taken by `local_dev`, to work in `repo`.
    fn take(&self, task: &str, row: &str, repo: &str) {
        self.event(task, Logs::taken(row, repo).into());
    }

    fn taken(row: &str, repo: &str) -> Taken {
        Taken {
            role: "developer".into(),
            member: "local_dev".into(),
            name: "dev".into(),
            row: row.into(),
            repos: vec![repo.into()],
            word: None,
            leaves: None,
            said: TakeSaid::default(),
        }
    }

    /// The same, where the take `leaves` a conversation, or goes with that of the row `joins`.
    fn takes(&self, task: &str, row: &str, leaves: Option<&str>, joins: Option<&str>) {
        let taken = Taken {
            leaves: leaves.map(str::to_owned),
            said: TakeSaid {
                joins: joins.map(str::to_owned),
                ..TakeSaid::default()
            },
            ..Logs::taken(row, "o/held")
        };
        self.event(task, taken.into());
    }

    /// `task` closed, leaving each of `owed` owing its answer.
    fn close(&self, task: &str, owed: &[&str]) {
        let owed = LearnedOwed {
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

    /// `member` said it learned nothing on `task`.
    fn learned(&self, task: &str, member: &str) {
        let event = Event {
            session: member.to_owned(),
            ..Logs::by_the_lead(Learned { note: None }.into())
        };
        self.append(task, &event.to_json().unwrap_or_else(|e| panic!("{e}")));
    }

    /// The closed tasks `kept` says `member` owes its answer on, or its refusal as the member reads it.
    fn owed(&self, kept: &KeptStaff, member: &str) -> Result<Vec<String>, String> {
        let tasks = kept.learned(member).map_err(|e| e.to_string())?;
        Ok(tasks.iter().map(ToString::to_string).collect())
    }

    /// The blocker `id` of `task`, addressed to `to`.
    fn block(&self, task: &str, id: &str, to: &str) {
        let blocker = Blocker {
            id: id.into(),
            role: "manager".into(),
            what: "Which menu?".into(),
            to: to.into(),
            options: Vec::new(),
            recommend: "the first".into(),
            details: None,
        };
        self.event(task, blocker.into());
    }

    /// `session` hired onto the standing staff as `name`.
    fn hire(&self, session: &str, name: &str) {
        self.append("staff", &hired(AT, session, name, "developer"));
    }
}

/// The ask of the member `member`.
fn asking(member: &str) -> Asking {
    let session: CompanySession = member.parse().unwrap_or_else(|e| panic!("{e}"));
    Asking {
        name: "dev-1".parse().unwrap_or_else(|e| panic!("{e}")),
        member: session.clone(),
        session,
    }
}

/// Break: leave the journal that takes no line in its place, or keep the index of a store that has none.
#[test]
fn a_write_that_the_journal_misses_is_read_at_the_next_look() {
    let logs = Logs::open();
    logs.task("T-0001", "local_one");
    let kept = KeptStaff::of(Arc::clone(logs.store.reading()));
    assert_eq!(logs.names(&kept), ["local_lead", "local_one"]);
    let journal = logs.root.join(JOURNAL);
    fs::set_permissions(&journal, Permissions::from_mode(0o400))
        .unwrap_or_else(|e| panic!("{e}"));
    logs.task("T-0002", "local_two");
    assert_eq!(logs.names(&kept), ["local_lead", "local_one", "local_two"]);
    logs.task("T-0003", "local_three");
    assert_eq!(
        logs.names(&kept),
        ["local_lead", "local_one", "local_three", "local_two"]
    );
}

/// The compiled tables close T-0008. Break: tell the words of a closed task's blocker to whoever asks, or leave it out.
#[test]
fn a_closed_tasks_blocker_tells_its_words_to_the_tasks_members_alone() {
    let logs = Logs::open();
    logs.task("T-0008", "local_dev");
    logs.task("T-0001", "local_other");
    for task in ["T-0008", "T-0001"] {
        logs.block(task, "B1", OWNER_WORD);
    }
    let kept = KeptBlockers {
        staff: Arc::new(KeptStaff::of(Arc::clone(logs.store.reading()))),
        build: Build::compiled(),
    };
    let read = |member: &str| {
        let blockers = kept
            .to_owner(&asking(member))
            .unwrap_or_else(|e| panic!("{e}"));
        let told = blockers.into_iter().map(|raised| {
            let words = raised.what.map(|what| (what, raised.recommend));
            (raised.blocker.to_string(), words)
        });
        told.collect::<Vec<_>>()
    };
    let words = || Some(("Which menu?".to_owned(), "the first".to_owned()));
    let open = ("T-0001 B1".to_owned(), words());
    assert_eq!(
        read("local_dev"),
        [open.clone(), ("T-0008 B1".to_owned(), words())]
    );
    assert_eq!(read("local_other"), [open, ("T-0008 B1".to_owned(), None)]);
}

/// Break: list each blocker of a task, or those of a closed one, and the owner is asked what waits on nobody.
#[test]
fn an_open_blocker_to_the_owner_is_read_until_it_is_resolved_or_its_task_closes() {
    let logs = Logs::open();
    for task in ["T-0001", "T-0002"] {
        logs.task(task, "local_dev");
        logs.block(task, "B1", OWNER_WORD);
    }
    logs.block("T-0001", "B2", "team-lead");
    logs.block("T-0001", "B3", OWNER_WORD);
    let kept = KeptStaff::of(Arc::clone(logs.store.reading()));
    let kept = KeptBlockers {
        staff: Arc::new(kept),
        build: Build::compiled(),
    };
    let read = || {
        let blockers = kept
            .to_owner(&asking("local_dev"))
            .unwrap_or_else(|e| panic!("{e}"));
        let named = blockers.iter().map(|blocker| blocker.blocker.to_string());
        named.collect::<Vec<_>>()
    };
    assert_eq!(read(), ["T-0001 B1", "T-0001 B3", "T-0002 B1"]);

    let resolved = Resolved {
        blocker: "B1".into(),
        decision: "the first".into(),
    };
    logs.event("T-0001", resolved.into());
    logs.step("T-0002", "done");
    assert_eq!(read(), ["T-0001 B3"]);
}

/// Break: `KeptStaff::members` that looks at no journal; the member the write to T-0001 assigns is missed.
#[test]
fn a_member_any_write_adds_after_an_ask_counts_at_the_next() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.hire("local_lead", "lead-1");
    let kept = KeptStaff::of(Arc::clone(logs.store.reading()));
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
        [
            "local_dev",
            "local_hired",
            "local_lead",
            "local_new",
            "local_third"
        ]
    );
}

/// An ask after a write takes each log as it stands then, a line put into another log by hand among them. Break: read
/// only the log the write landed, and the member put by hand into T-0002 is named by a new start alone.
#[test]
fn an_ask_after_a_write_takes_what_was_put_by_hand_too() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.task("T-0002", "local_peer");
    let kept = KeptStaff::of(Arc::clone(logs.store.reading()));
    assert_eq!(logs.names(&kept), ["local_dev", "local_lead", "local_peer"]);

    logs.by_hand("T-0002", &Logs::line(Logs::assigned("local_hand")));
    logs.assign("T-0001", "local_new");

    assert_eq!(
        logs.names(&kept),
        [
            "local_dev",
            "local_hand",
            "local_lead",
            "local_new",
            "local_peer"
        ]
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
    let kept = KeptStaff::of(Arc::clone(logs.store.reading()));
    assert_alike!(logs.read(&kept), logs.whole());
    assert_eq!(
        logs.names(&kept),
        ["local_dev", "local_hired", "local_lead"]
    );

    logs.assign("T-0001", "local_new");
    assert_alike!(logs.read(&kept), logs.whole());
    assert_eq!(
        logs.names(&kept),
        ["local_dev", "local_hired", "local_lead", "local_new"]
    );

    logs.fire("dev-9");
    let read = logs.read(&kept);
    assert_eq!(read.1, BTreeSet::from(["local_hired".to_owned()]));
    assert_alike!(read, logs.whole());
    assert_eq!(logs.names(&kept), ["local_dev", "local_lead", "local_new"]);
}

/// A developer of an open task is heard until the staff log fires it or hires another under its name, and again once
/// hired anew. Break: members built from the tasks alone, and the fired developer is still heard.
#[test]
fn a_task_s_developer_is_heard_only_while_it_has_not_left_the_staff() {
    let logs = Logs::open();
    logs.task("T-0001", "local_old");
    logs.hire("local_old", "dev-1");
    let kept = KeptStaff::of(Arc::clone(logs.store.reading()));
    assert!(logs.hears(&kept, "local_old"));

    logs.fire("dev-1");
    assert!(!logs.hears(&kept, "local_old"));

    logs.hire("local_old", "dev-1");
    assert!(logs.hears(&kept, "local_old"));

    logs.hire("local_new", "dev-1");
    assert!(!logs.hears(&kept, "local_old"));
    assert!(logs.hears(&kept, "local_new"));
}

/// A closed task holds each member its close left owing until that member's own answer is in: one member's answer
/// clears its item and not another's, a member the close did not name is held by nothing, a reopened task holds nobody,
/// and one closed again asks only who never answered. Break: clear a task's items once any answer is in, and the peer's
/// item goes with the developer's.
#[test]
fn a_closed_task_holds_each_member_it_left_owing_until_its_own_answer_is_in() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.assign("T-0001", "local_peer");
    logs.assign("T-0001", "local_other");
    logs.close("T-0001", &["local_dev", "local_peer"]);
    let kept = KeptStaff::of(Arc::clone(logs.store.reading()));
    let held = Ok(vec!["T-0001".to_owned()]);
    assert_eq!(logs.owed(&kept, "local_dev"), held);
    assert_eq!(logs.owed(&kept, "local_peer"), held);
    assert_eq!(logs.owed(&kept, "local_other"), Ok(Vec::new()));
    logs.learned("T-0001", "local_dev");
    assert_eq!(logs.owed(&kept, "local_dev"), Ok(Vec::new()));
    assert_eq!(logs.owed(&kept, "local_peer"), held);
    logs.step("T-0001", "execution");
    assert_eq!(logs.owed(&kept, "local_peer"), Ok(Vec::new()));
    logs.close("T-0001", &["local_dev", "local_peer"]);
    assert_eq!(logs.owed(&kept, "local_dev"), Ok(Vec::new()));
    assert_eq!(logs.owed(&kept, "local_peer"), held);
}

/// A closed task's owed answer handed to a new manager session holds that session as it held the old one, and holds the
/// old one no more.
#[test]
fn an_answer_handed_to_a_new_manager_holds_it_as_it_held_the_old_one() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.manage("T-0001", "local_old");
    logs.close("T-0001", &["local_old"]);
    let kept = KeptStaff::of(Arc::clone(logs.store.reading()));
    let held = Ok(vec!["T-0001".to_owned()]);
    assert_eq!(logs.owed(&kept, "local_old"), held);
    logs.manage("T-0001", "local_new");
    let unassigned = Unassigned {
        member: "local_old".into(),
    };
    logs.event("T-0001", unassigned.into());
    let owed = LearnedOwed {
        members: vec!["local_new".into()],
    };
    logs.event("T-0001", owed.into());
    assert_eq!(logs.owed(&kept, "local_new"), held);
    assert_eq!(logs.owed(&kept, "local_old"), Ok(Vec::new()));
}

/// Breaks, each in turn: count a row that is over; one of a task that is closed; or one that nobody took.
#[test]
fn a_held_row_tells_its_repositories_until_it_or_its_task_is_over() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.task("T-0002", "local_dev");
    let plan = |task: &str, rows: &str| {
        let text = format!("| task | owner | state |\n|---|---|---|\n{rows}");
        fs::write(logs.root.join(task).join("plan.md"), text)
            .unwrap_or_else(|e| panic!("{e}"));
    };
    plan(
        "T-0001",
        "| Held | dev (took; was free) | open |\n| Over | dev (took; was free) | done |\n| Free: o/free | free | open |\n",
    );
    plan("T-0002", "| Held | dev (took; was free) | open |\n");
    logs.take("T-0001", "Held", "o/held");
    logs.take("T-0001", "Over", "o/over");
    logs.take("T-0002", "Held", "o/other");
    let held = || {
        let kept = KeptStaff::of(Arc::clone(logs.store.reading()));
        kept.held().unwrap_or_else(|e| panic!("{e}"))
    };
    let repos = |names: &[&str]| -> BTreeSet<Repo> {
        let named = names.iter().map(|name| name.parse());
        named.collect::<Result<_, _>>().expect("repositories")
    };
    assert_eq!(held(), repos(&["o/held", "o/other"]));
    logs.close("T-0002", &[]);
    assert_eq!(held(), repos(&["o/held"]));
}

/// What a chat's lines in the staff log say, and who runs what by them.
impl Logs {
    /// The plan of T-0001 with `rows`, each its name and its owner cell.
    fn plans(&self, rows: &[(&str, &str)]) {
        let rows = rows
            .iter()
            .map(|(row, owner)| format!("| {row} | {owner} | open |\n"));
        let rows: String = rows.collect();
        let plan = format!("| task | owner | state |\n|---|---|---|\n{rows}");
        fs::write(self.root.join("T-0001").join("plan.md"), plan)
            .unwrap_or_else(|e| panic!("{e}"));
    }

    fn began(&self, session: &str, conversation: &str) {
        self.began_at(session, conversation, AT);
    }

    fn began_at(&self, session: &str, conversation: &str, at: &str) {
        let began = Change::Began(Began {
            at: at.parse().expect("a moment"),
            session: session.to_owned(),
            conversation: conversation.to_owned(),
            empty: true,
        });
        self.append("staff", &serde_json::to_string(&began).expect("a line"));
    }

    /// The lead `boss` takes the row `Held`.
    fn lead_takes_held(&self) {
        self.lead_takes_held_by(None);
    }

    /// The same, by the owner's `word`.
    fn lead_takes_held_by(&self, word: Option<WordId>) {
        self.plans(&[("Held", "boss (took; was free (team-lead))")]);
        let taken = Taken {
            role: "team-lead".into(),
            member: "local_boss".into(),
            name: "boss".into(),
            row: "Held".into(),
            repos: Vec::new(),
            word,
            leaves: None,
            said: TakeSaid::default(),
        };
        self.event("T-0001", taken.into());
    }

    fn holds(&self, session: &str, conversation: &str, action: &str) {
        self.holds_all(AT, session, conversation, &[action]);
    }

    /// `conversation` knows `actions` from `at` on, but for those that it knew before.
    fn holds_all(&self, at: &str, session: &str, conversation: &str, actions: &[&str]) {
        let actions = actions.iter().map(|one| one.parse().expect("an action"));
        let holds = Change::Holds(Holds {
            at: at.parse().expect("a moment"),
            session: session.to_owned(),
            conversation: conversation.to_owned(),
            actions: actions.collect(),
            begun: false,
            given: Vec::new(),
        });
        self.append("staff", &serde_json::to_string(&holds).expect("a line"));
    }

    fn judges(&self, session: &str, change: &str) {
        let verdict = Verdict {
            subject: subject(change).into(),
            ..verdict_of("developer", Decision::Changes)
        };
        self.by(session, verdict.into());
    }

    /// The member of `session` opened the seventh request.
    fn links(&self, session: &str) {
        let linked = PrLinked {
            url: SEVENTH.parse::<PullRequestRef>().expect("a link").into(),
            author: String::new(),
        };
        self.by(session, linked.into());
    }

    /// The member of `session` has its review as a developer since `at`.
    fn reads_since(&self, session: &str, at: &str) {
        let assigned = Change::Assigned(roster::Assigned {
            at: at.parse().expect("a moment"),
            action: REVIEW.parse().expect("an action"),
            session: session.to_owned(),
            group: vec!["developer".to_owned()],
        });
        self.append("staff", &serde_json::to_string(&assigned).expect("a line"));
    }

    /// `body` as a line of T-0001 that `session` writes.
    fn by(&self, session: &str, body: Body) {
        let event = Event {
            session: session.to_owned(),
            ..Logs::by_the_lead(body)
        };
        self.append("T-0001", &event.to_json().unwrap_or_else(|e| panic!("{e}")));
    }

    fn kept(&self) -> KeptStaff {
        KeptStaff::of(Arc::clone(self.store.reading()))
    }

    /// Whose chat runs what beside the seats that are `free`, each action as its key.
    fn runs(&self, free: &[Action]) -> Vec<(String, String)> {
        let runs = self
            .kept()
            .runs(Some(free), &settings(StaffLimits::default()).now());
        let runs = runs.unwrap_or_else(|e| panic!("{e}"));
        let texts = runs
            .all()
            .map(|(action, member)| (action.to_string(), member.to_owned()));
        texts.collect()
    }
}

fn run_by(action: &str, session: &str) -> (String, String) {
    (action.to_owned(), session.to_owned())
}

const HELD: &str = "developer/work/T-0001/Held";
const TAKEN: &str = "dev (took; was free (developer))";
const SEVENTH: &str = "https://github.com/o/held/pull/7";
const REVIEW: &str = "developer/review/o/held#7";

/// Breaks, each in turn: count the plan's owner without a take; keep the row with a chat that runs another conversation, or
/// whose conversation goes on with another action; or give it to a member that wrote it down as its own and never took it.
#[test]
fn an_action_is_run_by_the_chat_that_has_its_conversation_open() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.hire("local_dev", "dev");
    logs.hire("local_rev", "rev");
    logs.plans(&[("Held", TAKEN), ("Meant", "dev")]);
    logs.take("T-0001", "Held", "o/held");
    logs.links("local_dev");
    logs.reads_since("local_rev", AT);
    let runs = || logs.runs(&[]);
    let review = run_by(REVIEW, "local_rev");
    let held = run_by(HELD, "local_dev");
    assert_eq!(runs(), [held.clone(), review.clone()]);

    logs.began("local_dev", "one");
    logs.holds("local_dev", "one", HELD);
    assert_eq!(runs(), [held.clone(), review.clone()]);
    logs.holds("local_rev", "three", HELD);
    assert_eq!(
        runs(),
        [held.clone(), review.clone()],
        "it never took the row"
    );
    logs.holds("local_dev", "one", "developer/review/o/held#8");
    assert_eq!(
        runs(),
        slice::from_ref(&review),
        "its conversation is another one's now"
    );
    logs.holds("local_dev", "one", HELD);
    assert_eq!(runs(), [held, review.clone()]);
    logs.began("local_dev", "two");
    assert_eq!(runs(), [review], "its chat runs another conversation");
}

/// Breaks: drop a cancelled row from the chat that is on it, and nobody there reads that it stops; keep it there once that chat
/// went on; let that chat read what waits for whoever the row was given to, a lead too; or keep a row that its member let go.
#[test]
fn a_cancelled_row_is_run_by_the_chat_that_is_still_on_it_and_a_given_one_by_its_new_member()
 {
    let word: WordId = "W-0001".parse().expect("a word");
    let handed = Taken {
        member: "local_rev".into(),
        name: "rev".into(),
        word: Some(word),
        ..Logs::taken("Held", "o/held")
    };
    let cancelled = RowCancelled {
        row: "Held".to_owned(),
        state: Some("open".to_owned()),
        word,
    };
    let started = || {
        let logs = Logs::open();
        logs.task("T-0001", "local_dev");
        logs.hire("local_dev", "dev");
        logs.hire("local_rev", "rev");
        logs.plans(&[("Held", TAKEN)]);
        logs.take("T-0001", "Held", "o/held");
        logs.began("local_dev", "one");
        logs.holds("local_dev", "one", HELD);
        logs
    };
    let there = [run_by(HELD, "local_dev")];

    let logs = started();
    logs.by(OWNER_WORD, cancelled.into());
    logs.plans(&[]);
    assert_eq!(logs.runs(&[]), there);
    logs.began("local_dev", "two");
    assert_eq!(logs.runs(&[]), [], "its chat went on");

    let logs = started();
    logs.by(OWNER_WORD, handed.into());
    logs.plans(&[("Held", "rev (took; was free (developer))")]);
    assert_eq!(logs.runs(&[]), [], "what waits there is the new member's");
    logs.began("local_rev", "three");
    logs.holds("local_rev", "three", HELD);
    assert_eq!(logs.runs(&[]), [run_by(HELD, "local_rev")]);

    let logs = started();
    logs.plans(&[("Held", "free (developer)")]);
    assert_eq!(logs.runs(&[]), [], "no word of the owner's took it");

    let logs = started();
    logs.append("staff", &hired(AT, "local_boss", "boss", "team-lead"));
    logs.lead_takes_held_by(Some(word));
    assert_eq!(
        logs.runs(&[]),
        [run_by(
            HELD.replace("developer", "team-lead").as_str(),
            "local_boss"
        )],
        "a lead has it now"
    );
}

/// Breaks: look at the first row alone of a chat that took several, and it works on at the other one; or at each row that it ever
/// had, and it reads at one that it went on from.
#[test]
fn a_chat_of_several_rows_is_still_on_each_that_the_owner_takes_off() {
    let word: WordId = "W-0001".parse().expect("a word");
    let till = "developer/work/T-0001/Till";
    let started = || {
        let logs = Logs::open();
        logs.task("T-0001", "local_dev");
        logs.hire("local_dev", "dev");
        logs.hire("local_rev", "rev");
        logs.plans(&[("Held", TAKEN), ("Till", TAKEN)]);
        logs.take("T-0001", "Held", "o/held");
        logs.take("T-0001", "Till", "o/held");
        logs.began("local_dev", "one");
        logs.holds_all(AT, "local_dev", "one", &[HELD, till]);
        logs
    };
    let held = run_by(HELD, "local_dev");
    let cancelled = RowCancelled {
        row: "Till".to_owned(),
        state: Some("open".to_owned()),
        word,
    };

    let logs = started();
    logs.by(OWNER_WORD, cancelled.into());
    logs.plans(&[("Held", TAKEN)]);
    assert_eq!(logs.runs(&[]), [held.clone(), run_by(till, "local_dev")]);
    let fee = "developer/work/T-0001/Fee";
    logs.holds_all(
        "2027-01-01T00:00:00+00:00",
        "local_dev",
        "one",
        &[HELD, till, fee],
    );
    assert_eq!(logs.runs(&[]), [held], "it went on from that one");

    let logs = started();
    let handed = Taken {
        member: "local_rev".into(),
        name: "rev".into(),
        word: Some(word),
        ..Logs::taken("Till", "o/held")
    };
    logs.by(OWNER_WORD, handed.into());
    logs.plans(&[
        ("Held", TAKEN),
        ("Till", "rev (took; was free (developer))"),
    ]);
    let told = logs.kept().runs(Some(&[]), &set()).expect("who runs what");
    let mut again = told.clone();
    again.leaves(till.parse().expect("an action"), "local_dev");
    assert_eq!(told, again, "the chat before is still on it");
}

/// Break: ask for a conversation that was given the row, and a member whose chat is never exchanged reads nothing there.
#[test]
fn a_member_in_another_program_runs_the_row_that_it_took() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    let hired = Change::Hired {
        at: AT.parse().expect("a moment"),
        session: "local_dev".to_owned(),
        name: "dev".to_owned(),
        role: "developer".to_owned(),
        harness: "codex".to_owned(),
    };
    logs.append("staff", &serde_json::to_string(&hired).expect("a line"));
    logs.plans(&[("Held", TAKEN)]);
    logs.takes("T-0001", "Held", None, None);
    assert_eq!(
        logs.runs(&[]),
        [run_by("developer/work/T-0001/Held", "local_dev")]
    );
}

/// The settings that keep nobody from anything.
fn set() -> Arc<SettingsSet> {
    settings(StaffLimits::default()).now()
}

/// Breaks: name the first lead of a task or of all while they rest, and a word that was for a worker is read by nobody; or name
/// nobody at work where a manager is.
#[test]
fn a_lead_at_rest_hears_nothing_for_a_worker() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    for (key, role) in [
        ("one", "team-lead"),
        ("two", "team-lead"),
        ("boss", "manager"),
    ] {
        let session = format!("local_{key}");
        logs.append("staff", &hired(AT, &session, key, role));
        let assigned = Assigned {
            role: role.into(),
            member: session,
            name: key.into(),
            repo: None,
            reviews: String::new(),
        };
        logs.event("T-0001", assigned.into());
    }
    let hears = |lead: &str, of_none: &str| {
        let mut runners = Runners::default();
        runners.leads("T-0001".parse().expect("a task"), lead);
        runners.all_leads(vec![of_none.to_owned()]);
        let runs = logs.kept().runs(Some(&[]), &set());
        assert_eq!(runs.expect("who runs what"), runners);
        let action: Action = HELD.parse().expect("an action");
        let told = logs.kept().told(&action, &set());
        assert_eq!(told.expect("how it stands").lead.as_deref(), Some(lead));
    };
    let cases = [
        ("one", "local_two", "local_two"),
        ("two", "local_lead", "local_boss"),
    ];
    for (rests, lead, of_none) in cases {
        let rest = Change::Rest(Rest {
            at: AT.parse().expect("a moment"),
            name: rests.to_owned(),
            by: "local_boss".to_owned(),
            why: "the night".to_owned(),
            size: None,
        });
        logs.append("staff", &serde_json::to_string(&rest).expect("a line"));
        hears(lead, of_none);
    }
}

/// Break: count each member whose conversation the staff log names, and one whose chat nobody exchanges hears of its own work through
/// a lead.
#[test]
fn a_member_whose_chat_keeps_its_conversation_is_no_worker() {
    let logs = Logs::open();
    logs.hire("local_dev", "dev");
    logs.began("local_dev", "one");
    let runners = logs
        .kept()
        .runs(Some(&[]), &settings(StaffLimits::default()).now());
    assert_eq!(runners.expect("who runs what"), Runners::default());
}

/// Breaks: go by a line that a member writes of its own chat; have a chat that went on to other work read what is asked there;
/// give it to a member of another role; or have it wait for one at rest.
#[test]
fn a_research_is_run_by_the_chat_whose_conversation_was_begun_for_it() {
    const RESEARCH: &str = "developer/research/T-0001/Held";
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.hire("local_dev", "dev");
    logs.plans(&[("Held", TAKEN)]);
    logs.began("local_dev", "one");
    logs.holds("local_dev", "one", RESEARCH);
    assert_eq!(logs.runs(&[]), [], "only its member says so");
    let begun = |actions: &[&str]| {
        let actions = actions.iter().map(|one| one.parse().expect("an action"));
        let holds = Change::Holds(Holds {
            at: AT.parse().expect("a moment"),
            session: "local_dev".to_owned(),
            conversation: "one".to_owned(),
            actions: actions.collect(),
            begun: true,
            given: Vec::new(),
        });
        logs.append("staff", &serde_json::to_string(&holds).expect("a line"));
    };
    begun(&[RESEARCH]);
    assert_eq!(logs.runs(&[]), [run_by(RESEARCH, "local_dev")]);
    let works_on = || logs.kept().works_on("local_dev").expect("the staff log");
    let research: Action = RESEARCH.parse().expect("an action");
    assert_eq!(works_on().first(), Some(&research));
    let researches = logs.kept().researches().expect("the staff log");
    assert_eq!(researches, [RESEARCH.parse().expect("an action")].into());
    let rows = logs.kept().rows(&"T-0001".parse().expect("a task"));
    assert_eq!(rows.expect("the plan"), ["Held"]);
    begun(&[RESEARCH, "developer/work/T-0001/Oven"]);
    assert_eq!(logs.runs(&[]), []);
    let beside = Change::Holds(Holds {
        at: AT.parse().expect("a moment"),
        session: "local_dev".to_owned(),
        conversation: "one".to_owned(),
        actions: ["developer/work/T-0001/Oven", RESEARCH]
            .map(|one| one.parse().expect("an action"))
            .into(),
        begun: false,
        given: vec![RESEARCH.parse().expect("an action")],
    });
    logs.append("staff", &serde_json::to_string(&beside).expect("a line"));
    assert_eq!(logs.runs(&[]), [], "only its member says so");
    let answers = Change::Answers(Answers {
        at: AT.parse().expect("a moment"),
        session: "local_dev".to_owned(),
        conversation: "one".to_owned(),
        researches: vec![RESEARCH.parse().expect("an action")],
    });
    logs.append("staff", &serde_json::to_string(&answers).expect("a line"));
    assert_eq!(
        logs.runs(&[]),
        [run_by(RESEARCH, "local_dev")],
        "taken on beside a row"
    );
    assert_eq!(works_on(), [research], "an answer lies there too");
    begun(&["architect/research/T-0001/Held"]);
    assert_eq!(logs.runs(&[]), []);
    begun(&[RESEARCH]);
    let rest = Change::Rest(Rest {
        at: AT.parse().expect("a moment"),
        name: "dev".to_owned(),
        by: "local_boss".to_owned(),
        why: "the night".to_owned(),
        size: None,
    });
    logs.append("staff", &serde_json::to_string(&rest).expect("a line"));
    assert_eq!(logs.runs(&[]), [], "another one answers while it rests");
}

/// Breaks: count a chat that is on its way to a piece as there, and the conversation that it leaves reads what waits at the piece;
/// or go by the name of the conversation, which stays the same, and nobody reads it there.
#[test]
fn what_a_chat_has_yet_to_go_to_is_run_by_nobody() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.hire("local_dev", "dev");
    logs.plans(&[("Held", TAKEN), ("Oven", TAKEN)]);
    logs.began_at("local_dev", "one", "2026-12-18T05:00:00+00:00");
    logs.takes("T-0001", "Held", Some("one"), None);
    logs.takes("T-0001", "Oven", None, Some("Held"));
    assert_eq!(logs.runs(&[]), []);
    logs.began_at("local_dev", "one", "2026-12-18T07:00:00+00:00");
    let oven = run_by("developer/work/T-0001/Oven", "local_dev");
    assert_eq!(logs.runs(&[]), [run_by(HELD, "local_dev"), oven]);

    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.hire("local_rev", "rev");
    logs.links("local_dev");
    logs.reads_since("local_rev", AT);
    assert_eq!(logs.runs(&[]), [run_by(REVIEW, "local_rev")]);
}

/// Break: tell the room once it is open, and an answer in between knows of nobody.
#[test]
fn a_room_opens_knowing_who_runs_what() {
    struct NoSeats;
    impl Sitting for NoSeats {
        fn open(&self) -> Option<Vec<Action>> {
            Some(Vec::new())
        }
    }
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.hire("local_dev", "dev");
    logs.plans(&[("Held", TAKEN)]);
    logs.take("T-0001", "Held", "o/held");
    let room = Arc::new(Room::opening());
    let history = History {
        log: Vec::new(),
        tasks: "0".repeat(40),
    };
    let folder = logs.root.with_file_name("messages");
    let at = AT.parse().expect("a moment");
    let mailroom = Mailroom::start(&folder, &history, at).expect("a mailroom");
    Runs {
        room: Arc::clone(&room),
        staff: Arc::new(logs.kept()),
        seats: Arc::new(NoSeats),
        settings: settings(StaffLimits::default()),
        turn: Arc::default(),
    }
    .open(mailroom);
    let held = HELD.parse().expect("an action");
    assert!(room.read(|mailroom| mailroom.is_run_by(&held, "local_dev")));
}

/// Breaks: read the free role as it is written, and who takes the row runs another key; or refuse a row that is meant for a
/// member who did not take it yet.
#[test]
fn a_row_has_one_key_before_and_after_its_take() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.hire("local_dev", "dev");
    let key = |typed: &str| {
        let typed = typed.parse().expect("an action");
        let key = logs.kept().key(typed).unwrap_or_else(|e| panic!("{e}"));
        key.map(|action| action.to_string())
    };
    for cell in ["free (reviewer)", "dev"] {
        logs.plans(&[("Held", cell)]);
        assert_eq!(key("T-0001/Held").as_deref(), Some(HELD), "{cell}");
    }
    assert_eq!(key("architect/work/T-0001/Held").as_deref(), Some(HELD));
    assert_eq!(key("T-0001/None"), None);
    logs.plans(&[("Held", "dev (took; was free (reviewer))")]);
    logs.take("T-0001", "Held", "o/held");
    assert_eq!(logs.runs(&[]), [run_by(HELD, "local_dev")]);
}

/// Breaks: leave a question about a finding with nobody once its verdict is in; take its author, whose own review came
/// last, for its reader; or keep it from who takes the next look.
#[test]
fn a_review_without_a_seat_stays_with_who_gave_its_last_verdict() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.hire("local_dev", "dev");
    logs.hire("local_rev", "rev");
    logs.links("local_dev");
    logs.judges("local_rev", SEVENTH);
    logs.judges("local_dev", SEVENTH);
    assert_eq!(logs.runs(&[]), [run_by(REVIEW, "local_rev")]);
    let free = REVIEW.parse().expect("an action");
    assert_eq!(logs.runs(slice::from_ref(&free)), []);
    let unseen = logs
        .kept()
        .runs(None, &settings(StaffLimits::default()).now())
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(unseen.all().count(), 0, "a seat may be open");

    logs.began("local_rev", "one");
    logs.holds("local_rev", "one", REVIEW);
    logs.began("local_rev", "two");
    assert_eq!(logs.runs(&[]), []);
    let told = logs
        .kept()
        .told(&REVIEW.parse().expect("an action"), &set());
    let told = told.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(told.instead.as_deref(), Some("rev"));
}

/// Break: know the review by its request alone, and what was sent to its number is read by nobody.
#[test]
fn a_review_is_run_under_each_name_of_its_change() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.hire("local_rev", "rev");
    for body in numbered(SEVENTH) {
        logs.event("T-0001", body);
    }
    logs.links("local_dev");
    logs.reads_since("local_rev", AT);
    let runs = logs.runs(&[]);
    let by_number = run_by("developer/review/C-0001", "local_rev");
    assert_eq!(runs, [by_number, run_by(REVIEW, "local_rev")]);
}

/// Breaks: take a message to the row of a lead, who is written to by name; or keep what waited there from the lead.
#[test]
fn a_row_of_a_lead_names_the_lead_to_write_to() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.append("staff", &hired(AT, "local_boss", "boss", "team-lead"));
    logs.plans(&[("Held", "boss")]);
    let told = logs.kept().told(&HELD.parse().expect("an action"), &set());
    let told = told.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(told.instead.as_deref(), Some("boss"));

    logs.lead_takes_held();
    let held = run_by("team-lead/work/T-0001/Held", "local_boss");
    assert_eq!(logs.runs(&[]), [held], "what waited there before is read");
}

/// Breaks: leave out the commit of an earlier verdict; or tell the moment of the first verdict, or of the last one where the
/// request ended after it.
#[test]
fn a_request_is_judged_until_its_last_verdict_or_its_end() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.links("local_dev");
    let commits =
        ["a", "b"].map(|letter| letter.repeat(40).parse::<Sha>().expect("a commit"));
    let at = |hour: u32| -> At {
        let text = format!("2026-12-18T{hour:02}:00:00+00:00");
        text.parse().expect("a moment")
    };
    let writes = |hour, body: Body| {
        let event = Event {
            at: at(hour),
            session: "local_rev".to_owned(),
            body,
        };
        logs.append("T-0001", &event.to_json().unwrap_or_else(|e| panic!("{e}")));
    };
    let judged = || {
        let judged = logs.kept().judged().unwrap_or_else(|e| panic!("{e}"));
        let pr: PullRequestRef = SEVENTH.parse().expect("a link");
        let one = judged[&pr.repo][&pr.number].clone();
        (one.heads, one.last)
    };
    for (hour, commit) in [(7, &commits[0]), (8, &commits[1])] {
        let verdict = Verdict {
            subject: subject(SEVENTH).into(),
            sha: Some(commit.clone()),
            ..verdict_of("developer", Decision::Changes)
        };
        writes(hour, verdict.into());
    }
    assert_eq!(judged(), (commits.clone().into(), at(8)));
    let settled = PrSettled {
        url: SEVENTH.parse::<ChangeName>().expect("a link").into(),
        state: PrState::Merged,
    };
    writes(9, settled.into());
    assert_eq!(judged(), (commits.into(), at(9)));
}

/// Break: `KeptStaff::members` that waits for the staff's lock: the ask while another ask reads the store answers only
/// once that read lets go.
#[test]
fn an_ask_while_another_reads_the_store_takes_the_last_read() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    let kept = Arc::new(KeptStaff::of(Arc::clone(logs.store.reading())));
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
    let names = answer.recv_timeout(ANSWER).unwrap_or_else(|e| {
        panic!("the ask waited for the read that held the staff: {e}")
    });
    assert_eq!(names, ["local_dev", "local_lead"]);

    release.send(()).unwrap_or_else(|e| panic!("{e}"));
    reader
        .join()
        .unwrap_or_else(|_| panic!("the read panicked"))
        .unwrap_or_else(|e| panic!("{e}"));
    asker.join().unwrap_or_else(|_| panic!("the ask panicked"));
    assert_eq!(logs.names(&kept), ["local_dev", "local_lead", "local_new"]);
}

/// Break: ask a lead for a line that its take never writes, and it reads nothing of a row that a developer had before.
#[test]
fn a_lead_that_takes_a_row_from_a_developer_reads_what_waits_there() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.hire("local_dev", "dev");
    logs.append("staff", &hired(AT, "local_boss", "boss", "team-lead"));
    logs.began("local_dev", "one");
    logs.holds("local_dev", "one", HELD);
    logs.lead_takes_held();
    let held = run_by("team-lead/work/T-0001/Held", "local_boss");
    assert_eq!(logs.runs(&[]), [held]);
}

/// Breaks: say that nobody has a look, and a message to it is refused; keep it open once it was taken; or call a look over
/// with its row, which is done before it.
#[test]
fn a_later_look_is_an_action_of_who_wrote_it_until_it_is_taken() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.hire("local_dev", "dev");
    let action: Action = "developer/look/T-0001/Oven".parse().expect("an action");
    let stands = || {
        logs.kept()
            .told(&action, &set())
            .expect("how it stands")
            .standing
    };
    assert_eq!(stands(), Standing::Over);
    let at = AT.parse().expect("a moment");
    let look = Look {
        row: "T-0001/Oven".parse().expect("a row"),
        by: "dev".to_owned(),
        role: "developer".to_owned(),
    };
    let day = "2026-12-20".parse().expect("a day");
    let added = Reminders::default().add_look(day, "40 loaves a day", look, at);
    let (_, line) = added.expect("a look");
    logs.append("reminders", &line.line().expect("a line"));
    assert_eq!(stands(), Standing::Open);
    assert_eq!(logs.runs(&[]), [run_by(&action.to_string(), "local_dev")]);
}

/// Break: keep a request by the row that its text names, and a word that has its link alone finds no piece.
#[test]
fn a_request_is_of_the_first_row_that_it_was_linked_for() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.hire("local_dev", "dev");
    logs.plans(&[("Held", TAKEN)]);
    logs.take("T-0001", "Held", "o/held");
    let pr: PullRequestRef = SEVENTH.parse().expect("a link");
    let linked = PrLinked {
        url: pr.clone().into(),
        author: String::new(),
    };
    logs.by("local_dev", linked.into());
    let of = || {
        let runners = logs
            .kept()
            .runs(Some(&[]), &settings(StaffLimits::default()).now())
            .expect("who runs what");
        runners.work_of(&pr.clone().into()).map(ToString::to_string)
    };
    assert_eq!(of(), None, "its row is not known");
    let row = PrRow {
        url: pr.clone().into(),
        row: "Held".to_owned(),
        beside: Vec::new(),
    };
    logs.by("local_dev", row.into());
    assert_eq!(of().as_deref(), Some(HELD));
}

/// Breaks, each in turn: ask the lead of a task with one piece; count a dropped one; ask at a piece that is over, that no plan
/// holds, of a closed task or of a member who takes no row; or name a manager as the lead.
#[test]
fn a_comment_goes_to_the_piece_or_says_why_to_nobody_there() {
    let logs = Logs::open();
    logs.task("T-0001", "local_dev");
    logs.hire("local_dev", "dev");
    logs.hire("local_lead", "lead-1");
    let plan = |rows: &str| {
        let text = format!("| task | owner | state |\n|---|---|---|\n{rows}");
        fs::write(logs.root.join("T-0001").join("plan.md"), text)
            .unwrap_or_else(|e| panic!("{e}"));
    };
    let goes = |row: Option<&str>| {
        let task = "T-0001".parse().expect("a task");
        let row = row.map(|row| row.parse().expect("a row"));
        let set = settings(StaffLimits::default()).now();
        logs.kept()
            .goes_to(&task, row.as_ref(), &set)
            .unwrap_or_else(|e| panic!("{e}"))
    };
    let held = || CommentReader::Piece {
        action: HELD.parse().expect("an action"),
        lead: None,
    };
    let member = |why| CommentReader::Member { lead: None, why };
    assert_eq!(goes(None), member(NoPiece::Epic), "no plan yet");

    let one =
        format!("| Held | {TAKEN} | open |\n| Left | free (developer) | dropped |\n");
    plan(&one);
    assert_eq!((goes(None), goes(Some("Held"))), (held(), held()));
    assert_eq!(goes(Some("Left")), member(NoPiece::Over));
    assert_eq!(goes(Some("Never")), member(NoPiece::Unplanned));
    plan(&format!("{one}| Next | free (developer) | open |\n"));
    assert_eq!(
        (goes(None), goes(Some("Held"))),
        (member(NoPiece::Epic), held())
    );

    let lead = Assigned {
        role: "team-lead".into(),
        member: "local_lead".into(),
        name: "lead-1".into(),
        repo: None,
        reviews: String::new(),
    };
    logs.event("T-0001", lead.into());
    assert_eq!(goes(Some("Held")).lead(), Some("local_lead"));
    let claude = hired(AT, "local_gem", "gem", "developer");
    let gemini = claude.replace(
        r#""role": "developer""#,
        r#""role": "developer", "harness": "gemini""#,
    );
    assert_ne!(gemini, claude);
    logs.append("staff", &gemini);
    plan("| Held | only gem | open |\n");
    let CommentReader::Member { why, .. } = goes(Some("Held")) else {
        panic!("it takes no row: {gemini}")
    };
    assert_eq!(why, NoPiece::OtherProgram);
    logs.step("T-0001", "done");
    let closed = CommentReader::Member {
        lead: Some("local_lead".to_owned()),
        why: NoPiece::Closed,
    };
    assert_eq!(goes(Some("Held")), closed);
}
