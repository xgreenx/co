//! `co staff list`: each standing member's state by its live sessions, the watcher's wakes, its launcher or its
//! pause, and its unread count from the daemon's mailroom, by role then name.

use std::error::Error;
use std::fs;
use std::sync::Arc;

use co_core::{
    At, LauncherRecord, Limit, MemberName, Never, Pid, ProcessStart, SessionRecords, StaffLimits, StaffList, Wakes,
};
use co_fixtures::Suite;
use co_messages::messages::mailroom::{History, Mailroom};
use co_messages::messages::record::{MessageId, Record, Sent};
use co_messages::messages::room::Room;
use co_staff::harness::Launchers;
use co_staff::staff::Standings;
use co_store::roster::Change;
use co_store::store::Store;

type Outcome = Result<(), Box<dyn Error>>;

const AT: &str = "2026-12-17T09:00:00+00:00";

/// A staff of four in one store, a mailroom and the folders their state is read from.
struct Staff {
    standings: Standings,
    suite: Suite,
}

impl Staff {
    /// dev-1, down with two unread; rev-1, a reviewer the watcher woke; kimi-1, a developer in another harness whose
    /// launcher never ran; lead-1, paused at its plan's limit.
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
        let paused = Change::Paused {
            at,
            name: "lead-1".into(),
            until: "2026-12-18T05:00:00+00:00".parse()?,
            reason: "five-hour limit".into(),
            asking: Vec::new(),
        };
        let changes = [
            hire("dev-1", "developer", "claude"),
            hire("rev-1", "reviewer", "claude"),
            hire("kimi-1", "developer", "kimi"),
            hire("lead-1", "team-lead", "claude"),
            paused,
        ];
        let lines = changes.iter().map(Change::line).collect::<Result<Vec<_>, _>>()?;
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
            store: Arc::new(store),
            room: Arc::new(Room::of(mailroom)),
            records: SessionRecords(suite.root().join("sessions")),
            wakes: Wakes(wakes),
            launchers: Launchers(suite.root().join("co-harness")),
            limits: StaffLimits {
                limits: vec![Limit {
                    member: MemberName("dev-1".into()),
                    never: Never::Reviews,
                    reason: "a test".into(),
                }],
            },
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
            offer: false,
            wake: None,
        }))
    }
}

/// Each member's state, unread count, pause, last wake and limits, by role then name, as the board reads them.
#[test]
fn the_list_gives_each_member_s_state_queue_and_pause() -> Outcome {
    let staff = Staff::open()?;
    let list = staff.standings.list()?;
    let woke = staff
        .standings
        .wakes
        .woken_at("local_rev-1")
        .map(|at| at.to_string())
        .ok_or("rev-1's wake reads as ended")?;
    let json = list.to_json()?;
    let expected = format!(
        concat!(
            r#"{{"v": 1, "staff": ["#,
            r#"{{"session": "local_dev-1", "name": "dev-1", "role": "developer", "hired": "{at}", "state": "down", "#,
            r#""unread": 2, "paused": null, "woke": null, "limits": ["takes no reviews (a test)"]}}, "#,
            r#"{{"session": "local_kimi-1", "name": "kimi-1", "role": "developer", "hired": "{at}", "state": "down", "#,
            r#""unread": 0, "paused": null, "woke": null}}, "#,
            r#"{{"session": "local_rev-1", "name": "rev-1", "role": "reviewer", "hired": "{at}", "#,
            r#""state": "headless", "unread": 0, "paused": null, "woke": "{woke}"}}, "#,
            r#"{{"session": "local_lead-1", "name": "lead-1", "role": "team-lead", "hired": "{at}", "#,
            r#""state": "paused until 2026-12-18 05:00 UTC", "unread": 0, "#,
            r#""paused": {{"until": "2026-12-18T05:00:00+00:00", "reason": "five-hour limit"}}, "woke": null}}]}}"#
        ),
        at = AT,
        woke = woke,
    );
    assert_eq!(json, expected);
    drop(staff.suite);
    Ok(())
}

/// The table a member reads: name, role and state in columns, the unread count, a woken member's last wake, and what
/// a member never takes.
#[test]
fn the_table_prints_a_member_a_line() -> Outcome {
    let staff = Staff::open()?;
    let list: StaffList = staff.standings.list()?;
    let woke = list.staff[2].woke.clone().ok_or("rev-1 woke")?;
    assert_eq!(
        list.table(),
        format!(
            concat!(
                "dev-1                developer              down     2 unread, takes no reviews (a test)\n",
                "kimi-1               developer              down     0 unread\n",
                "rev-1                reviewer               headless 0 unread, woke {}\n",
                "lead-1               team-lead              paused until 2026-12-18 05:00 UTC 0 unread\n",
            ),
            woke
        )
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
    assert_eq!(launchers.state("kimi-1"), "idle");
    LauncherRecord {
        harness: Some(me.clone()),
        busy: true,
        ..between.clone()
    }
    .save(&folder)?;
    assert_eq!(launchers.state("kimi-1"), "working");
    LauncherRecord {
        launcher: Some(ProcessStart {
            started: "never".to_owned(),
            ..me
        }),
        ..LauncherRecord::default()
    }
    .save(&folder)?;
    assert_eq!(launchers.state("kimi-1"), "down");
    Ok(())
}

/// A member that is off reads `off` with its reason, whatever its sessions or pause say, and nothing waits on it.
///
/// Break: count its unread messages, and the line reads 2 unread; take the pause first, and lead-1 reads paused.
#[test]
fn a_member_that_is_off_lists_as_off_with_nothing_unread() -> Outcome {
    let mut staff = Staff::open()?;
    staff.standings.limits.limits = ["dev-1", "lead-1"]
        .map(|name| Limit {
            member: MemberName(name.into()),
            never: Never::Anything,
            reason: "a test".into(),
        })
        .into();
    let table = staff.standings.list()?.table();
    let lines: Vec<&str> = table.lines().filter(|line| line.contains("a test")).collect();
    assert_eq!(
        lines,
        [
            "dev-1                developer              off      0 unread, takes nothing (a test)",
            "lead-1               team-lead              off      0 unread, takes nothing (a test)",
        ]
    );
    Ok(())
}
