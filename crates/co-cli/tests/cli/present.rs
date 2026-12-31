//! `AtLimits`: whom a plan's usage limit stopped, in Claude Code and in another harness.

use std::{
    error::Error,
    fs,
    sync::Arc,
    time::Duration,
};

use co_cli::cmd::{
    daemon::present::{
        AtLimits,
        Present,
    },
    msg::ring::Machine,
};
use co_core::{
    At,
    Home,
    LauncherRecord,
    SessionRecords,
    StaffLimits,
    SystemClock,
    Wakes,
};
use co_fixtures::{
    Suite,
    settings::settings,
    store::GitStore,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        room::Room,
    },
    msg::stamps::Stamps,
};
use co_staff::{
    harness::Launchers,
    staff::Standings,
};
use co_store::{
    log::LogRow as _,
    roster::{
        Change,
        FOLDER,
        StartedPrograms,
    },
    store::StoreError,
};
use co_watch::{
    attendance::Attendance as _,
    rowfree::Limits as _,
};
use jiff::Timestamp;

const AT: &str = "2026-12-17T09:00:00+00:00";

/// A member of another harness has no transcript here: its launcher knows. Breaks: ask the transcripts alone, and it counts
/// as at rest; or count a refusal whose time is over.
#[test]
fn a_member_of_another_harness_is_at_its_limit_by_its_launcher()
-> Result<(), Box<dyn Error>> {
    let suite = Suite::open()?;
    let home = Home::at(suite.root());
    let git = GitStore::open();
    let store = git.store();
    let at: At = AT.parse()?;
    let hired = Change::Hired {
        at,
        session: "local_kimi-1".into(),
        name: "kimi-1".into(),
        role: "developer".into(),
        harness: "kimi".into(),
    };
    let lines = vec![hired.line()?];
    store.log(FOLDER, "staff", |_| Ok::<_, StoreError>(lines.clone()))?;
    let history = History {
        tasks: "9a8b7c".into(),
        log: Vec::new(),
    };
    let mailroom = Mailroom::start(&suite.root().join("messages"), &history, at)?;
    let sessions = suite.root().join("sessions");
    fs::create_dir_all(&sessions)?;
    let limits = AtLimits {
        present: Present(Standings {
            store: Arc::clone(store.reading()),
            room: Arc::new(Room::of(mailroom)),
            records: SessionRecords(sessions),
            wakes: Wakes(suite.root().join("wakes")),
            launchers: Launchers::of(&home),
            started: StartedPrograms::of(suite.root()),
            settings: settings(StaffLimits::default()),
            stamps: Arc::new(Stamps::of(suite.root().join("settings.json"))),
        }),
        machine: Machine::of(
            home.clone(),
            Arc::new(KeptStaff::of(Arc::clone(store.reading()))),
            Arc::new(SystemClock),
        ),
    };
    let rows = limits.rows()?;
    let [member] = &rows[..] else {
        return Err("one member".into());
    };
    let folder = home.launchers().join("kimi-1");
    fs::create_dir_all(&folder)?;
    let hour = Duration::from_secs(60 * 60);
    let now = Timestamp::now();
    for (refused_until, limited) in [
        (None, false),
        (Some(now + hour), true),
        (Some(now - hour), false),
    ] {
        let record = LauncherRecord {
            refused_until,
            ..LauncherRecord::default()
        };
        record.save(&folder)?;
        assert_eq!(limits.limited(member), limited, "{refused_until:?}");
    }
    Ok(())
}
