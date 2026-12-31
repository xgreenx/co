//! `co staff list`: each standing member's state by its live sessions, the watcher's wakes, its launcher or its
//! pause, and its unread count from the daemon's mailroom, by role then name.

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    sync::Arc,
};

use co_core::{
    At,
    Build,
    Doing,
    LauncherRecord,
    Limit,
    Never,
    Pid,
    Presence,
    ProcessStart,
    RoleNames,
    SessionRecord,
    SessionRecords,
    SettingsStamp,
    StaffLimits,
    StaffList,
    StoreJson,
    Wakes,
};
use co_fixtures::{
    Suite,
    member_name,
    settings::settings,
};
use co_messages::{
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        record::{
            MessageId,
            Record,
            Sent,
        },
        room::Room,
    },
    msg::stamps::Stamps,
};
use co_staff::{
    harness::Launchers,
    staff::{
        Standings,
        StandingsError,
    },
};
use co_store::{
    log::LogRow as _,
    roster::{
        Change,
        Rest,
        StartedPrograms,
    },
    store::Store,
};
use jiff::Timestamp;

type Outcome = Result<(), Box<dyn Error>>;

const AT: &str = "2026-12-17T09:00:00+00:00";

/// A staff of four in one store, a mailroom and the folders their state is read from.
struct Staff {
    standings: Standings,
    suite: Suite,
}

impl Staff {
    /// dev-1, down with two unread; rev-1, a reviewer the watcher woke; kimi-1, a developer in another harness whose
    /// launcher never ran; lead-1, down and put to rest.
    fn open() -> Result<Staff, Box<dyn Error>> {
        let suite = Suite::open()?;
        let store = Store::folder(suite.root().join("tasks"));
        let at: At = AT.parse()?;
        let hire = |name: &str, role: &str, harness: &str| Change::Hired {
            at,
            session: format!("local_{name}"),
            name: name.into(),
            role: role.into(),
            harness: harness.into(),
        };
        let changes = [
            hire("dev-1", "developer", "claude"),
            hire("rev-1", "reviewer", "claude"),
            hire("kimi-1", "developer", "kimi"),
            hire("lead-1", "team-lead", "claude"),
            Change::Rest(Rest {
                at,
                name: "lead-1".into(),
                by: "local_manager".into(),
                why: "a pause".into(),
                size: None,
            }),
        ];
        let lines = changes
            .iter()
            .map(Change::line)
            .collect::<Result<Vec<_>, _>>()?;
        store.write(|write| write.add_lines("staff", &lines, "hire"))?;
        let wakes = suite.root().join("wakes");
        fs::create_dir_all(&wakes)?;
        fs::write(
            wakes.join("local_rev-1.json"),
            r#"{"is_error": false, "session_id": "c-1"}"#,
        )?;
        let log: String = [1, 2]
            .iter()
            .map(|n| Ok(Staff::message(*n)?.line()? + "\n"))
            .collect::<Result<_, Box<dyn Error>>>()?;
        let history = History {
            tasks: "9a8b7c".into(),
            log: log.into_bytes(),
        };
        let mailroom = Mailroom::start(&suite.root().join("messages"), &history, at)?;
        let standings = Standings {
            store: Arc::clone(store.reading()),
            room: Arc::new(Room::of(mailroom)),
            records: SessionRecords(suite.root().join("sessions")),
            wakes: Wakes(wakes),
            launchers: Launchers(suite.root().join("co-harness")),
            started: StartedPrograms::of(suite.root()),
            settings: settings(StaffLimits {
                limits: vec![Limit {
                    member: member_name("dev-1"),
                    never: Never::Reviews,
                    reason: "a test".into(),
                }],
                ..StaffLimits::default()
            }),
            stamps: Arc::new(Stamps::of(suite.root().join("settings.json"))),
        };
        Ok(Staff { standings, suite })
    }

    /// Message `n` from the lead to dev-1.
    fn message(n: u32) -> Result<Record, Box<dyn Error>> {
        Ok(Record::Sent(Sent {
            id: format!("M-{n:04}").parse::<MessageId>()?,
            at: AT.parse()?,
            sender: "local_lead-1".into(),
            name: "lead-1".into(),
            to: vec!["local_dev-1".into()],
            address: "dev-1".into(),
            text: format!("message {n}"),
            meeting: None,
            notice: false,
            no_deadline: false,
            answer: false,
            reply: None,
            asks_back: false,
            acts: Vec::new(),
            files: Vec::new(),
            moved_from: None,
            follows: None,
            offer: false,
            wake: None,
            about: None,
            from: None,
            teller: None,
        }))
    }
}

/// Each member's state, unread count, last wake and limits, by role then name, as the board reads them.
#[test]
fn the_list_gives_each_member_s_state_and_queue() -> Outcome {
    let staff = Staff::open()?;
    let list = staff.standings.list()?;
    let woke = staff
        .standings
        .wakes
        .woken_at("local_rev-1")
        .map(|at| at.to_string())
        .ok_or("rev-1's wake reads as ended")?;
    let json = StoreJson { ascii: false }.write(&list)?;
    let expected = format!(
        concat!(
            r#"{{"v": 1, "staff": ["#,
            r#"{{"session": "local_dev-1", "name": "dev-1", "role": "developer", "hired": "{at}", "state": "down", "#,
            r#""unread": 2, "woke": null, "limits": ["takes no reviews (a test)"]}}, "#,
            r#"{{"session": "local_kimi-1", "name": "kimi-1", "role": "developer", "hired": "{at}", "state": "down", "#,
            r#""unread": 0, "woke": null}}, "#,
            r#"{{"session": "local_rev-1", "name": "rev-1", "role": "reviewer", "hired": "{at}", "#,
            r#""state": "headless", "unread": 0, "woke": "{woke}"}}, "#,
            r#"{{"session": "local_lead-1", "name": "lead-1", "role": "team-lead", "hired": "{at}", "#,
            r#""state": "down", "unread": 0, "woke": null, "limits": ["at rest since {at} (a pause)"]}}]}}"#
        ),
        at = AT,
        woke = woke,
    );
    assert_eq!(json, expected);
    drop(staff.suite);
    Ok(())
}

/// A member whose session said another stamp than the main checkout's settings have is marked, in the row and in the
/// printed line. Break: mark one that said none yet.
#[test]
fn a_member_on_older_settings_is_marked() -> Outcome {
    let staff = Staff::open()?;
    let text = r#"{"env": {"CO_SETTINGS_STAMP": ""}}"#;
    let now = SettingsStamp::of(text);
    fs::write(
        staff.suite.root().join("settings.json"),
        now.put(text).ok_or("a place for the stamp")?,
    )?;
    let old = SettingsStamp::of("{}");
    for (member, stamp) in [("dev-1", old), ("rev-1", now)] {
        staff.standings.stamps.hear(
            &member_name(member),
            Some(stamp),
            Timestamp::UNIX_EPOCH,
        );
    }
    let list = staff.standings.list()?;
    let marked: Vec<&str> = list
        .staff
        .iter()
        .filter(|row| row.older_settings)
        .map(|row| row.name.as_str())
        .collect();
    assert_eq!(marked, ["dev-1"]);
    let table = list.table(&RoleNames::default(), &BTreeMap::new());
    assert_eq!(table.matches("older settings at its last call").count(), 1);
    Ok(())
}

/// A member whose session runs a turn lists as working since the moment its session's record gives.
/// Break: leave `since` out of the row; the list says no moment.
#[test]
fn a_member_at_work_lists_since_when() -> Outcome {
    let staff = Staff::open()?;
    let me = Pid::own();
    let record = SessionRecord {
        pid: Some(me.0),
        proc_start: Some(me.read().ok_or("this process reads")?.start().started),
        host_session_id: Some("local_lead-1".into()),
        status: Some("busy".into()),
        status_updated_at: Some(1_000),
        ..SessionRecord::default()
    };
    let records = &staff.standings.records.0;
    fs::create_dir_all(records)?;
    fs::write(
        records.join(format!("{}.json", me.0)),
        serde_json::to_string(&record)?,
    )?;

    let list = staff.standings.list()?.staff;

    let timed: Vec<_> = list.iter().filter(|row| row.since.is_some()).collect();
    assert_eq!(timed.len(), 1);
    assert_eq!(
        (timed[0].name.as_str(), timed[0].state),
        ("lead-1", Presence::Working)
    );
    assert_eq!(timed[0].since, Some("1970-01-01T00:00:01+00:00".parse()?));
    Ok(())
}

/// The table a member reads: name, role and state in columns, the unread count, a woken member's last wake, what a
/// member never takes, and its rest.
#[test]
fn the_table_prints_a_member_a_line() -> Outcome {
    let staff = Staff::open()?;
    let list: StaffList = staff.standings.list()?;
    let woke = list.staff[2].woke.clone().ok_or("rev-1 woke")?;
    assert_eq!(
        list.table(&RoleNames::default(), &BTreeMap::new()),
        format!(
            concat!(
                "dev-1                developer              down     2 unread, takes no reviews (a test)\n",
                "kimi-1               developer              down     0 unread\n",
                "rev-1                reviewer               headless 0 unread, woke {}\n",
                "lead-1               team-lead              down     0 unread, at rest since 2026-12-17T09:00:00+00:00 (a pause)\n",
            ),
            woke
        )
    );
    Ok(())
}

/// Break: leave out what a member has to do, or say it of one that nothing tells of.
#[test]
fn the_table_says_what_a_member_has_to_do() -> Outcome {
    let staff = Staff::open()?;
    let list = staff.standings.list()?;
    let of = |row: usize| list.staff[row].session.clone();
    let doing = BTreeMap::from([
        (of(0), Doing::Works),
        (of(1), Doing::Free),
        (of(2), Doing::Free),
    ]);
    let table = list.table(&RoleNames::default(), &doing);
    let says: Vec<&str> = table
        .lines()
        .filter_map(|line| line.split(", ").nth(1))
        .collect();
    assert_eq!(says[..3], ["has a row to work on", "free", "free"]);
    assert!(says[3].starts_with("at rest since"), "{table}");
    Ok(())
}

/// A member stuck at a question says so in the table, and since when. Break: print the state alone.
#[test]
fn the_table_says_since_when_a_question_holds_a_member_up() -> Outcome {
    let staff = Staff::open()?;
    let mut list = staff.standings.list()?;
    list.staff.truncate(1);
    list.staff[0].state = Presence::Stuck;
    list.staff[0].since = Some("2026-12-18T10:00:00+00:00".parse()?);
    assert_eq!(
        list.table(&RoleNames::default(), &BTreeMap::new()),
        "dev-1                developer              stuck    2 unread, at a question in its window since \
         2026-12-18T10:00:00+00:00, takes no reviews (a test)\n"
    );
    Ok(())
}

/// A member that had its name before a role was called so says why no message to that name arrives; a member
/// named by a role's key and every other one says nothing. Break: leave the clash out of the line, or take a key for one.
#[test]
fn a_member_named_as_a_role_is_called_says_so() -> Outcome {
    let staff = Staff::open()?;
    let suite = Suite::open()?;
    fs::write(
        suite.root().join("roles.toml"),
        "[role.architect]\ncalled = \"kimi-1\"\n[role.dev-1]\n",
    )?;
    let table = staff
        .standings
        .list()?
        .table(&Build::at(suite.root()).role_names()?, &BTreeMap::new());
    let lines: Vec<&str> = table
        .lines()
        .filter(|line| line.contains("role."))
        .collect();
    assert_eq!(
        lines,
        [
            "kimi-1               developer              down     0 unread, role.architect is called the same, so its \
             name reaches nobody: call the role otherwise"
        ]
    );
    Ok(())
}

/// A member in another harness is idle while its launcher runs between summons, working while the CLI it started for a
/// summon runs, and down while no launcher does.
#[test]
fn a_launcher_reads_idle_between_summons_and_working_during_one() -> Outcome {
    let suite = Suite::open()?;
    let launchers = Launchers(suite.root().join("co-harness"));
    let me = Pid::own().read().ok_or("this process reads")?.start();
    let folder = suite.root().join("co-harness").join("kimi-1");
    fs::create_dir_all(&folder)?;
    let between = LauncherRecord {
        launcher: Some(me.clone()),
        ..LauncherRecord::default()
    };
    between.save(&folder)?;
    assert_eq!(launchers.state("kimi-1"), Presence::Idle);
    LauncherRecord {
        harness: Some(me.clone()),
        busy: true,
        ..between
    }
    .save(&folder)?;
    assert_eq!(launchers.state("kimi-1"), Presence::Working);
    LauncherRecord {
        launcher: Some(ProcessStart {
            started: "never".to_owned(),
            ..me
        }),
        ..LauncherRecord::default()
    }
    .save(&folder)?;
    assert_eq!(launchers.state("kimi-1"), Presence::Down);
    Ok(())
}

/// A member that is off reads `off` with its reason, whatever its sessions say, and nothing waits on it.
///
/// Break: count its unread messages, and the line reads 2 unread.
#[test]
fn a_member_that_is_off_lists_as_off_with_nothing_unread() -> Outcome {
    let mut staff = Staff::open()?;
    let off = |name| Limit {
        member: member_name(name),
        never: Never::Anything,
        reason: "a test".into(),
    };
    staff.standings.settings = settings(StaffLimits {
        limits: ["dev-1", "lead-1"].map(off).into(),
        ..StaffLimits::default()
    });
    let table = staff
        .standings
        .list()?
        .table(&RoleNames::default(), &BTreeMap::new());
    let lines: Vec<&str> = table
        .lines()
        .filter(|line| line.contains("a test"))
        .collect();
    assert_eq!(
        lines,
        [
            "dev-1                developer              off      0 unread, takes nothing (a test)",
            "lead-1               team-lead              off      0 unread, takes nothing (a test), at rest since 2026-12-17T09:00:00+00:00 (a pause)",
        ]
    );
    Ok(())
}

/// With no session records read, nobody can tell who works, so there is no list. Break: list every member as down.
#[test]
fn a_list_whose_session_records_do_not_read_is_refused() -> Outcome {
    let staff = Staff::open()?;
    fs::write(staff.suite.root().join("sessions"), "")?;
    let refused = staff.standings.list().err().ok_or("no list")?;
    assert!(matches!(refused, StandingsError::Sessions(_)), "{refused}");
    Ok(())
}
