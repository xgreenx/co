//! The roster as its log writes it: members by hire and fire, their personas, the owner's holds, lifts and
//! revokes.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    error::Error,
    fs,
    sync::Arc,
    time::SystemTime,
};

use co_core::{
    Assigned,
    At,
    Build,
    CompanyRoles,
    Created,
    Env,
    Event,
    HOST_SESSION,
    Home,
    PANEL,
    Pid,
    PrRow,
    Proc,
    Refusal,
    SessionRecord,
    SessionRecords,
    WATCHER,
    company::{
        OWNER,
        OWNER_WORD,
    },
};
use co_fixtures::{
    Suite,
    github::OWNER_LOGIN,
    store::GitStore,
    tasks::{
        TaskFolder,
        URL,
        linked,
        pull,
        session,
    },
};
use co_session::prompt::Prompted;
use co_store::{
    action::Action,
    log::LogRow as _,
    roster::{
        Began,
        CLAUDE,
        Change,
        FOLDER,
        Hire,
        Hold,
        Holding,
        Holds,
        Laid,
        Left,
        Member,
        Proof,
        Roster,
        RosterError,
        Running,
        Session,
        SessionError,
        Standing,
        StartedPrograms,
        Stops,
    },
    store::StoreError,
    task::Task,
};
use jiff::Timestamp;

/// A member's pause and its end, as staff logs hold them.
const PAUSES: [&str; 2] = [
    r#"{"v": 1, "kind": "paused", "at": "2026-12-17T10:33:00+00:00", "name": "moss-9", "until": "2026-12-17T15:00:00+00:00", "reason": "limit: café ✓", "asking": ["M-1", "M-2"]}"#,
    r#"{"v": 1, "kind": "resumed", "at": "2026-12-17T10:33:00+00:00", "name": "moss-9"}"#,
];

/// One line of each kind as the staff log holds it: a member's change in ASCII, the owner's words as said.
const WRITTEN: [&str; 14] = [
    r#"{"v": 1, "kind": "rest", "at": "2026-12-17T10:33:00+00:00", "name": "dev-9", "by": "local_m", "why": "a pause"}"#,
    r#"{"v": 1, "kind": "rest-end", "at": "2026-12-17T10:33:00+00:00", "name": "dev-9", "by": "local_m"}"#,
    r#"{"v": 1, "kind": "hired", "at": "2026-12-17T10:33:00+00:00", "session": "local_a1", "name": "dev-9", "role": "developer"}"#,
    r#"{"v": 1, "kind": "hired", "at": "2026-12-17T10:33:00+00:00", "session": "local_moss-9", "name": "zo\u00eb-9", "role": "developer", "harness": "codex"}"#,
    r#"{"v": 1, "kind": "persona", "at": "2026-12-17T10:33:00+00:00", "name": "dev-9", "by": "manager", "reason": "hired", "text": "You test first, caf\u00e9 \u2028 \u2713."}"#,
    r#"{"v": 1, "kind": "held", "at": "2026-12-17T10:40:01.482113+00:00", "entry": "u-1", "words": "stop all, café ✓"}"#,
    r#"{"v": 1, "kind": "lifted", "at": "2026-12-17T11:00:00.000001+00:00", "entry": "u-2", "words": "go on"}"#,
    r#"{"v": 1, "kind": "lifted", "at": "2026-12-17T10:33:00+00:00", "entry": "u-3", "words": "dev-9 go on", "said": "2026-12-17T11:05:00.250000+00:00", "members": ["local_a1"]}"#,
    r#"{"v": 1, "kind": "revoked", "at": "2026-12-17T09:33:20.500000+00:00", "entry": "u-4", "words": "revoke that ✓"}"#,
    r#"{"v": 1, "kind": "fired", "at": "2026-12-17T10:33:00+00:00", "name": "zo\u00eb-9"}"#,
    r#"{"v": 1, "kind": "quiet", "at": "2026-12-17T10:33:00+00:00", "on": true, "by": "manager"}"#,
    r#"{"v": 1, "kind": "quiet", "at": "2026-12-17T10:33:00+00:00", "on": false, "by": "owner", "word": "W-0001"}"#,
    r#"{"v": 1, "kind": "began", "at": "2026-12-17T10:33:00+00:00", "session": "local_a1", "conversation": "c-1", "empty": true}"#,
    r#"{"v": 1, "kind": "holds", "at": "2026-12-17T10:33:00+00:00", "session": "local_a1", "conversation": "c-1", "actions": ["developer/work/T-0001/Menu"]}"#,
];

/// When each change in these tests was made, but where a test needs its own.
const AT: &str = "2026-12-17T10:33:00+00:00";

fn at(text: &str) -> At {
    text.parse().expect("a moment")
}

fn hired(name: &str, role: &str, harness: &str) -> Change {
    Change::Hired {
        at: at(AT),
        session: format!("local_{name}"),
        name: name.to_owned(),
        role: role.to_owned(),
        harness: harness.to_owned(),
    }
}

/// `session` hired as `name`.
fn sat(session: &str, name: &str) -> Change {
    Change::Hired {
        at: at(AT),
        session: session.to_owned(),
        name: name.to_owned(),
        role: "developer".to_owned(),
        harness: CLAUDE.to_owned(),
    }
}

fn persona(name: &str, text: &str) -> Change {
    Change::Persona {
        at: at(AT),
        name: name.to_owned(),
        by: "manager".to_owned(),
        reason: "hired".to_owned(),
        text: text.to_owned(),
    }
}

fn fired(name: &str) -> Change {
    Change::Fired {
        at: at(AT),
        name: name.to_owned(),
    }
}

fn held(when: &str, entry: &str) -> Change {
    Change::Held {
        at: at(when),
        entry: entry.to_owned(),
        words: "stop".to_owned(),
        except: Default::default(),
    }
}

fn lifted(entry: &str, stops: Option<Stops>) -> Change {
    Change::Lifted {
        at: at(AT),
        entry: entry.to_owned(),
        words: "go on".to_owned(),
        stops,
    }
}

/// A roster log made of changes.
trait Log {
    /// The log's text, a line each.
    fn text(&self) -> String;
    /// The roster it writes.
    fn roster(&self) -> Roster;
}

impl Log for [Change] {
    fn text(&self) -> String {
        self.iter()
            .map(|change| change.line().expect("a line") + "\n")
            .collect()
    }

    fn roster(&self) -> Roster {
        self.text().parse().expect("a roster")
    }
}

/// Break: take an empty name for one, and the member shows as nothing.
#[test]
fn a_member_its_task_names_empty_goes_by_the_staffs_name_or_its_session() {
    let folder = TaskFolder::open();
    let manager = session("local_m");
    let mut task = folder.create("One", &manager);
    for (member, name) in [
        ("local_dev-9", ""),
        ("local_gone", ""),
        ("local_dev-8", "given"),
    ] {
        let assigned = Assigned {
            role: "developer".into(),
            member: member.into(),
            name: name.into(),
            repo: None,
            reviews: String::new(),
        };
        task = folder
            .append(&task.id, &manager, assigned.into(), None)
            .expect("an assignment");
    }
    let staff = [
        hired("dev-9", "developer", CLAUDE),
        hired("dev-8", "developer", CLAUDE),
    ]
    .roster();
    let names = ["local_dev-9", "local_gone", "local_dev-8"]
        .map(|member| task.name_of(member, &staff));
    assert_eq!(names, ["dev-9", "local_gone", "given"]);
}

#[test]
fn every_kind_writes_back_byte_for_byte() {
    for line in WRITTEN {
        let change: Change = serde_json::from_str(line).expect(line);
        assert_ne!(change, Change::Other, "{line}");
        assert_eq!(change.line().expect("a line"), line);
    }
}

/// Break: let every new conversation move `since`, and a member that goes on in another one with its memory forgets that
/// a row of its own ended.
#[test]
fn a_session_runs_its_newest_conversation_since_its_last_empty_one() {
    let began = |when: &str, conversation: &str, empty: bool| {
        Change::Began(Began {
            at: at(when),
            session: "local_a1".to_owned(),
            conversation: conversation.to_owned(),
            empty,
        })
    };
    let (heard, went_on) = ("2026-12-17T11:00:00+00:00", "2026-12-17T12:00:00+00:00");
    let mut log = vec![began(heard, "c-1", false), began(went_on, "c-2", false)];
    let runs = |log: &[Change]| log.roster().running.remove("local_a1");
    let running = |conversation: &str, since: &str, ended: &[&str]| {
        Some(Running {
            conversation: conversation.to_owned(),
            since: at(since),
            ended: ended.iter().map(ToString::to_string).collect(),
        })
    };
    assert_eq!(runs(&log), running("c-2", heard, &[]));
    let cleared = "2026-12-17T13:00:00+00:00";
    log.push(began(cleared, "c-3", true));
    assert_eq!(runs(&log), running("c-3", cleared, &["c-2"]));
    log.push(began("2026-12-17T14:00:00+00:00", "c-2", false));
    assert_eq!(
        runs(&log),
        running("c-2", cleared, &[]),
        "a person went back to it"
    );
}

/// Breaks: leave the actions of a content that went for another's with the chat; say that a chat runs what it left; keep a
/// conversation with the chat that ran it before; hide an earlier conversation behind a take in another chat; or forget by
/// which action a content is kept once it lies in no chat.
#[test]
fn a_conversation_knows_what_its_newest_line_says() {
    let hour = |hour: u32| at(&format!("2026-12-17T{hour}:00:00+00:00"));
    let action = |row: &str| -> Action {
        let key = format!("developer/work/T-0001/{row}");
        key.parse().expect("an action")
    };
    let began = |when: u32, chat: &str, conversation: &str, empty: bool| {
        Change::Began(Began {
            at: hour(when),
            session: chat.to_owned(),
            conversation: conversation.to_owned(),
            empty,
        })
    };
    let holds = |when: u32, chat: &str, conversation: &str, rows: &[&str]| {
        Change::Holds(Holds {
            at: hour(when),
            session: chat.to_owned(),
            conversation: conversation.to_owned(),
            actions: rows.iter().map(|row| action(row)).collect(),
            begun: false,
            given: Vec::new(),
        })
    };
    let in_chat =
        |session: &'static str, conversation: &'static str, runs, when| Holding {
            session,
            conversation,
            since: hour(when),
            runs,
        };
    let [menu, bell, fee] = ["Menu", "Bell", "Fee"].map(action);
    let hired = |chat: &str| Change::Hired {
        at: hour(10),
        session: chat.to_owned(),
        name: chat.to_owned(),
        role: "developer".into(),
        harness: CLAUDE.to_owned(),
    };

    // A chat whose conversations nobody follows runs the last one that was given something.
    let mut log = vec![
        hired("chat-1"),
        hired("chat-2"),
        holds(10, "chat-1", "c-0", &["Fee"]),
        holds(10, "chat-1", "c-1", &["Menu", "Bell"]),
    ];
    let roster = log.roster();
    assert_eq!(roster.holding(&bell), [in_chat("chat-1", "c-1", true, 10)]);
    assert_eq!(roster.holding(&fee), [in_chat("chat-1", "c-0", false, 10)]);
    assert_eq!(
        roster.known_to("chat-1", "c-1"),
        [menu.clone(), bell.clone()]
    );

    log.push(began(11, "chat-1", "c-2", true));
    let roster = log.roster();
    assert_eq!(roster.holding(&menu), [in_chat("chat-1", "c-1", false, 10)]);
    assert!(roster.known_to("chat-1", "c-2").is_empty());

    // Another chat takes the row before it has the conversation, then goes on in it.
    log.push(holds(12, "chat-2", "c-3", &["Menu"]));
    let taken = [
        in_chat("chat-2", "c-3", true, 12),
        in_chat("chat-1", "c-1", false, 10),
    ];
    assert_eq!(log.roster().holding(&menu), taken);
    log.push(began(13, "chat-2", "c-1", false));
    let roster = log.roster();
    assert_eq!(roster.holding(&bell), [in_chat("chat-2", "c-1", true, 13)]);

    // Its content went for that of another action, under the same name.
    log.push(holds(14, "chat-2", "c-1", &["Fee"]));
    let roster = log.roster();
    assert!(roster.holding(&bell).is_empty());
    assert_eq!(roster.known_to("chat-2", "c-1"), [fee]);
    // Of the two contents that begin with it the newer counts, which never knew the other row.
    assert!(roster.kept_by(&menu).eq([&menu]));
    assert_eq!(roster.kept_by(&bell).count(), 0);
}

/// Breaks: count from the newest line of a conversation, and each later take in it moves all that it knows; forget where a
/// content lies once another chat is given its action; or have a chat run something whose member left.
#[test]
fn a_later_take_moves_nothing_that_was_known_before() {
    let action = |row: &str| -> Action {
        let key = format!("developer/work/T-0001/{row}");
        key.parse().expect("an action")
    };
    let holds = |hour: u32, chat: &str, conversation: &str, rows: &[&str]| {
        Change::Holds(Holds {
            at: at(&format!("2026-12-17T{hour}:00:00+00:00")),
            session: chat.to_owned(),
            conversation: conversation.to_owned(),
            actions: rows.iter().map(|row| action(row)).collect(),
            begun: false,
            given: Vec::new(),
        })
    };
    let log = [
        holds(10, "chat-1", "c-1", &["Menu"]),
        holds(11, "chat-2", "c-2", &["Menu"]),
        holds(12, "chat-1", "c-1", &["Menu", "Bell"]),
        holds(13, "chat-2", "c-2", &["Menu", "Fee", "Bell"]),
        holds(14, "chat-2", "c-3", &["Fee", "Bell"]),
    ];
    let roster = log.roster();
    let holding = roster.holding(&action("Menu"));
    let told: Vec<(&str, At)> = holding
        .iter()
        .map(|one| (one.conversation, one.since))
        .collect();
    let since = |hour: u32| at(&format!("2026-12-17T{hour}:00:00+00:00"));
    assert_eq!(told, [("c-2", since(11)), ("c-1", since(10))]);
    assert!(holding.iter().all(|one| !one.runs), "nobody is hired");
    let [menu, bell, fee] = ["Menu", "Bell", "Fee"].map(action);
    assert!(roster.kept_by(&bell).eq([&fee, &menu]));
    assert!(roster.given().into_iter().eq([&bell, &fee, &menu]));
}

/// Break: read what a stored content is before a take of the same again, and the daemon's word that it began it is gone.
#[test]
fn a_take_of_the_same_again_leaves_what_the_daemon_began() {
    let bell: Action = "developer/work/T-0001/Bell".parse().expect("an action");
    let holds = |hour: u32, begun| {
        Change::Holds(Holds {
            at: at(&format!("2026-12-17T{hour}:00:00+00:00")),
            session: "chat-1".to_owned(),
            conversation: "c-1".to_owned(),
            actions: vec![bell.clone()],
            begun,
            given: Vec::new(),
        })
    };
    let roster = [holds(10, true), holds(11, false)].roster();
    assert_eq!(roster.content(&bell), (&[bell.clone()][..], true));
}

/// Breaks: count a stored content that is laid in another chat as one that began there; or lose when one began as another of its
/// actions keeps it.
#[test]
fn a_content_began_when_it_did_wherever_it_lies() {
    let action = |row: &str| -> Action {
        let key = format!("developer/work/T-0001/{row}");
        key.parse().expect("an action")
    };
    let time = |hour: u32| at(&format!("2026-12-17T{hour}:00:00+00:00"));
    let holds = |hour: u32, (chat, conversation): (&str, &str), rows: &[&str]| {
        Change::Holds(Holds {
            at: time(hour),
            session: chat.to_owned(),
            conversation: conversation.to_owned(),
            actions: rows.iter().map(|row| action(row)).collect(),
            begun: false,
            given: Vec::new(),
        })
    };
    let began = |hour: u32, chat: &str, conversation: &str| {
        Change::Began(Began {
            at: time(hour),
            session: chat.to_owned(),
            conversation: conversation.to_owned(),
            empty: true,
        })
    };
    let laid = |hour: u32, chat: &str, anew: bool| {
        Change::Laid(Laid {
            at: time(hour),
            session: chat.to_owned(),
            folder: None,
            anew,
            began: None,
        })
    };
    let (first, other) = (("chat-1", "c-1"), ("chat-2", "c-2"));
    let mut log = vec![began(10, "chat-1", "c-1"), holds(10, first, &["Menu"])];
    assert_eq!(log.roster().began(&action("Menu")), Some(time(10)));
    // Another chat, which was given nothing yet, goes on with it.
    log.extend([
        began(11, "chat-2", "c-2"),
        holds(11, other, &["Menu"]),
        laid(11, "chat-2", false),
    ]);
    assert_eq!(log.roster().began(&action("Menu")), Some(time(10)));
    log.push(holds(12, other, &["Bell", "Menu"]));
    assert_eq!(log.roster().began(&action("Bell")), Some(time(10)));
    log.extend([
        began(13, "chat-2", "c-2"),
        holds(13, other, &["Bell"]),
        laid(13, "chat-2", true),
    ]);
    assert_eq!(log.roster().began(&action("Bell")), Some(time(13)));
}

/// A cleared session keeps the flags it started with, and only its record names the new conversation. Breaks: take the
/// record's without asking the log, and a record somebody wrote names any conversation; refuse whenever the two
/// differ, and a cleared member has none.
#[test]
fn a_cleared_session_runs_the_conversation_its_log_and_its_record_name()
-> Result<(), Box<dyn Error>> {
    let began = |conversation: &str, empty: bool| {
        Change::Began(Began {
            at: at("2026-12-17T11:00:00+00:00"),
            session: "local_a1".to_owned(),
            conversation: conversation.to_owned(),
            empty,
        })
    };
    let log = [began("c-1", false), began("c-2", true)];
    let (heard, cleared) = (log[..1].roster(), log.roster());
    let runs = |roster: &Roster,
                resumed: &str,
                recorded: &str|
     -> Result<Option<String>, Box<dyn Error>> {
        let folder = Suite::open()?;
        let claude = Proc {
            pid: Pid(4242),
            ppid: Pid(1),
            exe: "/Users/x/.local/share/claude/versions/2.1.0".to_owned(),
            argv: ["claude", "--resume", resumed].map(str::to_owned).to_vec(),
            env: Some([(HOST_SESSION.to_owned(), "local_a1".to_owned())].into()),
            since: 0,
        };
        let record = SessionRecord {
            pid: Some(claude.pid.0),
            proc_start: Some(claude.start().started),
            session_id: Some(recorded.to_owned()),
            ..SessionRecord::default()
        };
        fs::write(
            folder.root().join("4242.json"),
            serde_json::to_vec(&record)?,
        )?;
        Ok(roster.conversation(&SessionRecords(folder.root().to_owned()), &[claude]))
    };
    assert_eq!(
        runs(&heard, "c-1", "c-1")?.as_deref(),
        Some("c-1"),
        "resumed"
    );
    assert_eq!(
        runs(&cleared, "c-1", "c-2")?.as_deref(),
        Some("c-2"),
        "cleared"
    );
    assert_eq!(
        runs(&cleared, "c-2", "c-2")?.as_deref(),
        Some("c-2"),
        "resumed after it"
    );
    assert_eq!(
        runs(&cleared, "c-1", "c-9")?,
        None,
        "a record of a conversation no start told of"
    );
    assert_eq!(
        runs(&Roster::default(), "c-1", "c-2")?,
        None,
        "a session the log says nothing of"
    );
    Ok(())
}

#[test]
fn a_hire_and_its_persona_make_a_member_in_its_harness() {
    let roster = [
        hired("dev-9", "developer", CLAUDE),
        persona("dev-9", "You test first."),
        hired("moss-9", "developer", "codex"),
        persona("gone-1", "Nobody's."),
    ]
    .roster();
    let member = |name: &str, harness: &str, persona: &str| Member {
        session: format!("local_{name}"),
        name: name.to_owned(),
        role: "developer".to_owned(),
        hired: at(AT),
        persona: persona.to_owned(),
        harness: harness.to_owned(),
    };
    assert_eq!(
        roster.members(),
        [
            member("dev-9", CLAUDE, "You test first."),
            member("moss-9", "codex", "")
        ]
    );
    let line = hired("dev-9", "developer", CLAUDE).line().expect("a line");
    assert!(!line.contains("harness"), "{line}");
}

#[test]
fn a_fire_takes_the_member_and_a_hire_again_comes_last() {
    let mut log = vec![
        hired("moss-9", "developer", "codex"),
        hired("dev-9", "developer", CLAUDE),
        fired("moss-9"),
        fired("nobody"),
    ];
    let roster = log.roster();
    assert_eq!(roster.member("moss-9"), None);
    assert_eq!(roster.fired, BTreeSet::from(["local_moss-9".to_owned()]));
    log.push(hired("moss-9", "developer", "codex"));
    let roster = log.roster();
    let names: Vec<&str> = roster.members().iter().map(|m| m.name.as_str()).collect();
    assert_eq!(
        (names, &roster.fired),
        (vec!["dev-9", "moss-9"], &BTreeSet::new())
    );
}

#[test]
fn a_name_hired_twice_is_one_member_in_its_first_place() {
    let roster = [
        hired("dev-9", "developer", CLAUDE),
        hired("arch-9", "architect", CLAUDE),
        hired("dev-9", "reviewer", CLAUDE),
    ]
    .roster();
    let held: Vec<(&str, &str)> = roster
        .members()
        .iter()
        .map(|m| (m.name.as_str(), m.role.as_str()))
        .collect();
    assert_eq!(held, [("dev-9", "reviewer"), ("arch-9", "architect")]);
}

/// Break: a hire that only overwrites the member, and the session it replaced is in no list of the roster.
#[test]
fn a_hire_over_a_name_takes_the_session_that_had_it_off_the_staff() {
    let roster = [sat("local_old", "dev-9"), sat("local_new", "dev-9")].roster();
    let standing: Vec<&str> = roster
        .members()
        .iter()
        .map(|m| m.session.as_str())
        .collect();
    assert_eq!(standing, ["local_new"]);
    assert_eq!(
        roster.former().collect::<Vec<_>>(),
        [Left {
            session: "local_old",
            name: "dev-9",
            heir: Some("local_new"),
        }]
    );
}

/// Break: a hire that fires whoever had the name, the hired session included.
#[test]
fn a_session_hired_again_under_its_name_stays_on_the_staff() {
    let roster = [
        hired("dev-9", "developer", CLAUDE),
        hired("dev-9", "reviewer", CLAUDE),
    ]
    .roster();
    assert_eq!(roster.fired, BTreeSet::new());
}

/// A session that stands under two names leaves the staff with the last of them. Break: fire a session whatever other
/// name it stands under.
#[test]
fn a_session_that_lost_one_of_its_names_is_off_the_staff_only_with_the_other() {
    let mut log = vec![
        sat("local_two", "dev-9"),
        sat("local_two", "lead-9"),
        sat("local_new", "dev-9"),
    ];
    assert_eq!(log.roster().fired, BTreeSet::new());
    log.push(fired("lead-9"));
    assert_eq!(
        log.roster().former().collect::<Vec<_>>(),
        [Left {
            session: "local_two",
            name: "lead-9",
            heir: None,
        }]
    );
}

/// Break: refuse a kind the roster does not know, and a staff log that holds a pause reads as no roster.
#[test]
fn a_stored_pause_and_its_end_read_and_change_nothing() {
    let hired = [hired("moss-9", "developer", "codex")];
    let stored = hired.text() + &PAUSES.join("\n");
    let roster: Roster = stored.parse().expect("a roster");
    assert_eq!(roster.members(), hired.roster().members());
}

#[test]
fn a_hold_stands_until_a_lift_and_a_lift_of_stops_leaves_it() {
    let said = at("2026-12-17T11:05:00.250000+00:00");
    let stops = Stops {
        said,
        members: vec!["local_dev-9".to_owned(), "local_arch-9".to_owned()],
    };
    let mut log = vec![
        held("2026-12-17T10:40:01.482113+00:00", "u-1"),
        lifted("u-2", Some(stops)),
    ];
    let hold = Hold {
        at: at("2026-12-17T10:40:01.482113+00:00"),
        entry: "u-1".to_owned(),
        words: "stop".to_owned(),
        except: Default::default(),
    };
    let roster = log.roster();
    assert_eq!(roster.hold, Some(hold.clone()));
    assert_eq!(hold.to_string(), standing());
    assert_eq!(
        roster.lifted,
        BTreeMap::from([
            ("local_arch-9".to_owned(), said),
            ("local_dev-9".to_owned(), said)
        ])
    );
    log.push(lifted("u-3", None));
    let roster = log.roster();
    assert_eq!(roster.hold, None);
    assert_eq!(
        roster.lifts,
        BTreeSet::from(["u-2".to_owned(), "u-3".to_owned()])
    );
    assert_eq!(roster.last_held(), Some(hold.at));
}

/// Break: read a hold said again as nothing new, and what the owner said before it lifts it; or as one that begins anew,
/// and everybody is told of it twice.
#[test]
fn a_hold_said_again_is_lifted_only_by_what_was_said_after_it() {
    let roster = [
        held("2026-12-17T10:00:00+00:00", "W-0001"),
        held("2026-12-17T10:06:00+00:00", "W-0003"),
    ]
    .roster();
    let now = moment("2026-12-17T10:08:00Z");
    let between = word("W-0002", "2026-12-17T10:05:00+00:00");
    assert!(roster.lift(&between, now).is_err());
    assert!(
        roster
            .lift(&word("W-0004", "2026-12-17T10:07:00+00:00"), now)
            .is_ok()
    );
    assert_eq!(roster.last_held(), Some(at("2026-12-17T10:00:00+00:00")));
    assert!(
        roster.held_by("W-0001") && roster.held_by("W-0003") && !roster.held_by("W-0002")
    );
}

/// Break: compare a word with the hold written last alone, and one that lifts the owner's word lifts what the owner
/// typed, or said with a newer word, after it.
#[test]
fn a_word_lifts_only_when_said_after_every_hold_since_the_last_lift() {
    let typed = held("2026-12-17T11:00:00+00:00", "u-9");
    let late = held("2026-12-17T12:00:00+00:00", "W-0002");
    let newer = held("2026-12-17T11:30:00+00:00", "W-0004");
    let now = moment("2026-12-17T13:00:00Z");
    let go_on = word("W-0003", "2026-12-17T10:00:00+00:00");
    assert!(
        [typed.clone(), late.clone()]
            .roster()
            .lift(&go_on, now)
            .is_err()
    );
    assert!([newer, late.clone()].roster().lift(&go_on, now).is_err());
    assert!(
        [typed, lifted("u-10", None), late]
            .roster()
            .lift(&go_on, now)
            .is_ok()
    );
}

/// Break: compare a word with when the hold was written, and one said after a stop that was carried out late lifts
/// nothing.
#[test]
fn of_two_words_the_later_number_wins_whenever_the_hold_was_written() {
    let roster = [held("2026-12-17T11:00:00+00:00", "W-0002")].roster();
    let now = moment("2026-12-17T12:00:00Z");
    assert!(
        roster
            .lift(&word("W-0003", "2026-12-17T10:00:00+00:00"), now)
            .is_ok()
    );
    assert!(
        roster
            .lift(&word("W-0001", "2026-12-17T11:30:00+00:00"), now)
            .is_err()
    );
}

#[test]
fn a_revoke_read_twice_is_one_prompt_in_its_first_place() {
    let revoked = |when: &str, entry: &str, words: &str| Change::Revoked {
        at: at(when),
        entry: entry.to_owned(),
        words: words.to_owned(),
    };
    let roster = [
        revoked("2026-12-17T09:33:20.500000+00:00", "u-4", "revoke that"),
        revoked("2026-12-17T09:40:00+00:00", "u-5", "and that"),
        revoked(
            "2026-12-17T09:33:20.500000+00:00",
            "u-4",
            "revoke that, again",
        ),
    ]
    .roster();
    let when =
        |text: &str| SystemTime::from(text.parse::<Timestamp>().expect("a moment"));
    let read: Vec<(&str, SystemTime, bool, &str, &str)> = roster
        .revokes
        .iter()
        .map(|p| {
            (
                p.uuid.as_str(),
                p.at,
                p.person,
                p.words.as_str(),
                p.cwd.as_str(),
            )
        })
        .collect();
    assert_eq!(
        read,
        [
            (
                "u-4",
                when("2026-12-17T09:33:20.5Z"),
                true,
                "revoke that, again",
                ""
            ),
            ("u-5", when("2026-12-17T09:40:00Z"), true, "and that", ""),
        ]
    );
}

#[test]
fn a_kind_a_field_or_a_blank_line_this_version_does_not_know_is_passed_over() {
    let text = [
        r#"{"v": 1, "kind": "poll", "at": "2026-12-17T10:33:00+00:00", "name": "dev-9"}"#,
        "",
        r#"{"v": 2, "kind": "hired", "at": "2026-12-17T10:33:00+00:00", "session": "local_dev-9", "name": "dev-9", "role": "developer", "seat": "x"}"#,
        r#"{"v": 1, "kind": "lifted", "at": "2026-12-17T10:33:00+00:00", "entry": "u-1", "words": "go", "said": "2026-12-17T10:33:00+00:00"}"#,
    ]
    .join("\n");
    let roster: Roster = text.parse().expect("a roster");
    assert_eq!(
        roster.members(),
        [hired("dev-9", "developer", CLAUDE)].roster().members()
    );
    assert_eq!(roster.lifted, BTreeMap::new());
}

#[test]
fn a_line_that_is_no_change_names_its_number() {
    let text = [
        hired("dev-9", "developer", CLAUDE).line().expect("a line"),
        "{\"v\": 1, \"kind\"".to_owned(),
    ]
    .join("\n");
    let error = text.parse::<Roster>().err().expect("a refusal");
    assert!(
        matches!(error, RosterError::Line { line: 2, .. }),
        "{error}"
    );
    let held = r#"{"v": 1, "kind": "held", "at": "2026-12-17T10:33:00Z", "entry": "u-1", "words": "stop"}"#;
    assert!(matches!(
        held.parse::<Roster>(),
        Err(RosterError::Line { line: 1, .. })
    ));
}

/// A lifted line that names members lifts only their stops; one whose `said` is missing or does not read is refused,
/// so it never lifts the owner's hold as a line with no members does.
#[test]
fn a_lift_of_stops_that_does_not_read_is_refused_and_lifts_no_hold() {
    let held = held("2026-12-17T10:40:01.482113+00:00", "u-1")
        .line()
        .expect("a line");
    let line = |stops: &str| {
        format!(
            r#"{{"v": 1, "kind": "lifted", "at": "{AT}", "entry": "u-2", "words": "go on"{stops}}}"#
        )
    };
    for stops in [
        r#", "members": ["local_dev-9"]"#,
        r#", "members": ["local_dev-9"], "said": "soon""#,
        r#", "members": ["local_dev-9"], "said": null"#,
        r#", "members": ["local_dev-9"], "said": "2026-12-17T10:00:00Z""#,
        r#", "members": null, "said": "2026-12-17T11:05:00.250000+00:00""#,
        r#", "members": null"#,
        r#", "members": "local_dev-9", "said": "2026-12-17T11:05:00.250000+00:00""#,
    ] {
        let text = [held.clone(), line(stops)].join("\n");
        let refused = text.parse::<Roster>().err();
        assert!(
            matches!(refused, Some(RosterError::Line { line: 2, .. })),
            "{stops}: {refused:?}"
        );
    }
    let text = [
        held,
        line(
            r#", "members": ["local_dev-9"], "said": "2026-12-17T11:05:00.250000+00:00""#,
        ),
    ]
    .join("\n");
    let roster: Roster = text.parse().expect("a roster");
    assert!(roster.hold.is_some(), "a lift of stops leaves the hold");
    assert_eq!(roster.lifted.keys().collect::<Vec<_>>(), ["local_dev-9"]);
}

#[test]
fn the_harness_of_each_member_answers_who_runs_in_claude_code() {
    let roster = [
        hired("dev-9", "developer", CLAUDE),
        hired("arch-9", "architect", CLAUDE),
        hired("moss-9", "developer", "codex"),
        hired("arch-8", "architect", "kimi"),
    ]
    .roster();
    let claude = [
        "local_dev-9",
        "local_moss-9",
        "local_arch-8",
        "local_unknown",
    ]
    .map(|s| roster.is_claude(s));
    assert_eq!(claude, [true, false, false, true]);
    assert_eq!(
        roster.by_session("local_moss-9").map(|m| m.name.as_str()),
        Some("moss-9")
    );
}

#[test]
fn a_reviewer_counts_for_the_developer_position() {
    let positions = ["reviewer", "developer", "architect", "team-lead"]
        .map(CompanyRoles::position_of);
    assert_eq!(
        positions,
        ["developer", "developer", "architect", "team-lead"]
    );
}

#[test]
fn the_roster_of_a_store_is_its_staff_log() {
    let fixture = GitStore::open();
    let store = fixture.store();
    assert!(
        Roster::of(&store)
            .expect("an empty roster")
            .members()
            .is_empty()
    );
    let lines = [
        hired("dev-9", "developer", CLAUDE),
        persona("dev-9", "You test first."),
    ]
    .map(|change| change.line().expect("a line"));
    store
        .log(FOLDER, "hire", |_| Ok::<_, StoreError>(lines.to_vec()))
        .expect("the hire");
    assert_eq!(
        fixture.committed("staff/events.jsonl"),
        lines.join("\n") + "\n"
    );
    let roster = Roster::of(&store).expect("a roster");
    assert_eq!(
        roster.member("dev-9").map(|m| m.persona.as_str()),
        Some("You test first.")
    );
}

/// Breaks: keep the roster past a change of its file, and a hire is not seen; read it at each ask, and the second is
/// another one.
#[test]
fn a_store_reads_its_roster_again_only_once_the_staff_log_changed() {
    let fixture = GitStore::open();
    let store = fixture.store();
    let hire = |name: &str| {
        let line = hired(name, "developer", CLAUDE).line().expect("a line");
        store
            .log(FOLDER, "hire", |_| Ok::<_, StoreError>(vec![line.clone()]))
            .expect("the hire");
    };
    let names = |roster: &Roster| {
        roster
            .members()
            .iter()
            .map(|m| m.name.clone())
            .collect::<Vec<_>>()
    };
    assert!(
        store
            .roster()
            .expect("an empty roster")
            .members()
            .is_empty()
    );
    hire("dev-9");
    let first = store.roster().expect("a roster");
    assert_eq!(names(&first), ["dev-9"]);
    assert!(Arc::ptr_eq(
        &first,
        &store.roster().expect("the same roster")
    ));
    hire("dev-8");
    assert_eq!(names(&store.roster().expect("a roster")).len(), 2);
}

#[test]
fn a_session_id_is_a_desktop_id_or_a_headless_claudes_uuid() {
    let ids = [
        "local_m",
        "local_0a-1",
        "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0",
        "local_",
        "local_-a",
        "local_A",
        "local_a_b",
        "0F1E2D3C-4B5A-6978-8796-A5B4C3D2E1F0",
        "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0x",
        "dev-8",
    ];
    let taken = ids.map(Session::is_id);
    assert_eq!(
        taken,
        [
            true, true, true, false, false, false, false, false, false, false
        ]
    );
}

#[test]
fn the_environment_names_the_host_session_else_the_conversation() {
    let env = |pairs: &[(&str, &str)]| {
        Env(pairs
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect())
    };
    let session = |id: &str, claude: Option<&str>| Session {
        id: id.to_owned(),
        claude: claude.map(str::to_owned),
    };
    let both = env(&[
        ("CLAUDE_CODE_HOST_SESSION_ID", "local_m"),
        ("CLAUDE_CODE_SESSION_ID", "c-1"),
    ]);
    let conversation = env(&[
        ("CLAUDE_CODE_HOST_SESSION_ID", ""),
        ("CLAUDE_CODE_SESSION_ID", "c-1"),
    ]);
    let found = [
        Session::from_env(&both, Some("c-2")),
        Session::from_env(&conversation, Some("c-2")),
        Session::from_env(&env(&[("CLAUDE_CODE_SESSION_ID", "")]), Some("c-2")),
        Session::from_env(&env(&[]), None),
        Session::from_env(&env(&[]), Some("")),
    ];
    assert_eq!(
        found,
        [
            Ok(session("local_m", Some("c-1"))),
            Ok(session("c-1", Some("c-1"))),
            Ok(session("c-2", Some("c-2"))),
            Err(SessionError::Unnamed),
            Err(SessionError::Unnamed),
        ]
    );
}

#[test]
fn no_session_runs_a_process_with_no_claude_recorded_above_it() {
    let suite = Suite::open().expect("a folder");
    assert_eq!(
        Session::of_process(
            &Home::at(suite.root()),
            Some(StartedPrograms::of(suite.root()))
        ),
        Err(SessionError::NoClaude)
    );
}

/// A session joins the staff under a free name of its own and one of the build's roles; each refusal names its way
/// out. Break: drop the check of the names on the staff, and the hire takes dev-9's place without a word.
#[test]
fn a_hire_takes_a_free_name_and_a_known_role() {
    let build = Build::compiled();
    let now = moment("2026-12-17T10:33:00Z");
    let roster = [hired("dev-9", "developer", CLAUDE)].roster();
    let hire = |session, name, role| {
        roster.hire(
            Hire {
                session,
                name,
                role,
                harness: CLAUDE,
            },
            &build,
            now,
        )
    };
    let line = |change: Change| change.line().expect("a line");
    assert_eq!(
        hire("local_a1", "dev-1", "developer").map(line),
        Ok(
            r#"{"v": 1, "kind": "hired", "at": "2026-12-17T10:33:00+00:00", "session": "local_a1", "name": "dev-1", "role": "developer"}"#
                .to_owned()
        )
    );
    let refused = |session, name, role| {
        hire(session, name, role)
            .expect_err("a refusal")
            .to_string()
    };
    assert_eq!(
        refused("dev-1", "dev-1", "developer"),
        format!("\"dev-1\" is no session id: {}", Session::ID_FORMS)
    );
    assert_eq!(
        refused("local_a1", "Dev 1", "developer"),
        "session name \"Dev 1\": lowercase letters, digits and dashes, as in the sidebar"
    );
    for role in ["boss", "manager"] {
        let refused = refused("local_a1", "dev-1", role);
        assert!(
            refused.starts_with(&format!(
                "no member of the staff has the role {role:?}; roles: "
            )),
            "{refused}"
        );
    }
    for name in [
        "developer",
        "manager",
        OWNER_WORD,
        OWNER_LOGIN,
        &*PANEL,
        WATCHER,
    ] {
        assert_eq!(
            refused("local_a1", name, "developer"),
            format!(
                "{name} is the name of a role, of the owner or of co itself: give the member another"
            )
        );
    }
    assert_eq!(
        refused("local_a1", "dev-9", "developer"),
        "dev-9 is session local_dev-9 on the staff: give another name, or first run `co staff fire dev-9`"
    );
    assert_eq!(
        refused("local_dev-9", "dev-1", "developer"),
        "session local_dev-9 is dev-9 on the staff: first run `co staff fire dev-9`"
    );
}

/// A company hires for a role by what it calls it, and the log holds the role's key. Break: write down the role as it was
/// given, and a role called otherwise tomorrow loses its members.
#[test]
fn a_hire_for_a_role_called_otherwise_is_logged_by_its_key() {
    let suite = Suite::open().expect("a folder");
    let roles = "[role.manager]\ncalled = \"chef\"\n[role.developer]\ncalled = \"cook\"\n[role.waiter]\n";
    fs::write(suite.root().join("roles.toml"), roles).expect("the roles are written");
    let build = Build::at(suite.root());
    let hire = |name, role| {
        let session = "local_a1";
        [].roster().hire(
            Hire {
                session,
                name,
                role,
                harness: CLAUDE,
            },
            &build,
            moment("2026-12-17T10:33:00Z"),
        )
    };
    for role in ["cook", "developer"] {
        let hired = hire("dev-1", role).expect("a hire");
        assert!(matches!(hired, Change::Hired { role, .. } if role == "developer"));
    }
    let refused = |name, role| hire(name, role).expect_err("a refusal").to_string();
    for role in ["chef", "boss"] {
        let expected =
            format!("no member of the staff has the role {role:?}; roles: cook, waiter");
        assert_eq!(refused("dev-1", role), expected);
    }
    for name in ["cook", "chef", "developer"] {
        let refused = refused(name, "cook");
        assert!(
            refused.starts_with(&format!("{name} is the name of a role")),
            "{refused}"
        );
    }
}

/// A member fired is off the staff; a name no member has is refused.
#[test]
fn a_fire_takes_a_member_off_the_staff() {
    let now = moment("2026-12-17T10:33:00Z");
    let member = hired("dev-9", "developer", CLAUDE);
    let roster = [member.clone()].roster();
    let gone = [member, roster.fire("dev-9", now).expect("a fire")].roster();
    assert_eq!(gone.members(), []);
    assert_eq!(
        gone.fire("dev-9", now).expect_err("a refusal").to_string(),
        "no member \"dev-9\" on the staff: `co staff list` names them"
    );
}

/// The line of a hold given at 10:40.
fn standing() -> String {
    format!("held by {OWNER} since 2026-12-17 10:40 UTC: wait")
}

/// The refusal of words no prompt holds, `which` naming the prompts it looked at.
fn untyped(which: &str) -> String {
    format!(
        "no prompt a person typed into your session{which} holds exactly these words: give the whole of {OWNER}'s \
         message, without what the app put around it"
    )
}

/// A prompt `uuid` a person typed at `when`, as co-session reads it: its words folded.
fn typed(uuid: &str, when: &str, words: &str) -> Prompted {
    Prompted {
        uuid: uuid.to_owned(),
        at: SystemTime::from(Timestamp::from(at(when))),
        person: true,
        words: words.to_owned(),
        cwd: String::new(),
    }
}

/// `words` as the manager gives them, held against the prompts `typed`.
fn spoken<'p>(words: &'p str, typed: &'p [Prompted]) -> Proof<'p> {
    Proof::Prompt { words, typed }
}

/// The word `id` from the owner's page, in which "go on" was typed at `when`.
fn word(id: &str, when: &str) -> Proof<'static> {
    Proof::Word {
        id: id.parse().expect("a word's number"),
        at: at(when),
        typed: " go\non ",
        prompts: &[],
    }
}

/// The moment a change is made at, to the microsecond.
fn moment(text: &str) -> Timestamp {
    text.parse().expect("a moment")
}

/// The holds that a roster keeps.
trait HoursHeld {
    /// When each lifted hold that held `row` of T-0001 began and ended.
    fn hours_held(&self, row: &str) -> Vec<(Timestamp, Timestamp)>;
}

impl HoursHeld for Roster {
    fn hours_held(&self, row: &str) -> Vec<(Timestamp, Timestamp)> {
        let held = self
            .ended_holds
            .iter()
            .filter(|ended| !ended.except.lets("T-0001", row));
        held.map(|ended| (ended.began.into(), ended.ended.into()))
            .collect()
    }
}

/// The owner's words held all work: the newest prompt holding the whole of them, however their spaces fall, is the
/// hold's, and its line holds the words with one space between them.
#[test]
fn a_hold_on_words_typed_in_the_session_stands() {
    let said = [
        typed("u-1", "2026-12-17T10:38:00+00:00", "stop all work"),
        typed("u-2", "2026-12-17T10:39:00+00:00", "stop all work"),
        typed("u-3", "2026-12-17T10:39:30+00:00", "something else"),
    ];
    let hold = Roster::default()
        .hold(
            &spoken("  stop all\nwork ", &said),
            Default::default(),
            moment("2026-12-17T10:40:01.482113Z"),
        )
        .expect("a hold");
    assert_eq!(
        Change::from(hold.clone()).line().expect("a line"),
        r#"{"v": 1, "kind": "held", "at": "2026-12-17T10:40:01.482113+00:00", "entry": "u-2", "words": "stop all work"}"#
    );
    let roster = [Change::from(hold)].roster();
    assert_eq!(roster.hold.map(|hold| hold.to_string()), Some(standing()));
}

/// Words no person typed whole into the session are refused, part of a prompt and a prompt no person typed too.
#[test]
fn a_hold_on_words_not_typed_is_refused() {
    let passed = Prompted {
        person: false,
        ..typed("u-9", "2026-12-17T10:39:00+00:00", "stop all work")
    };
    let said = [
        typed(
            "u-1",
            "2026-12-17T10:38:00+00:00",
            "please stop all work now",
        ),
        passed,
    ];
    let now = moment("2026-12-17T10:40:00Z");
    let refused =
        Roster::default().hold(&spoken("stop all work", &said), Default::default(), now);
    assert_eq!(refused.map_err(|r| r.reason().to_owned()), Err(untyped("")));
}

/// Break: hold again on a prompt that said the hold, and it gets a line at each try.
#[test]
fn a_prompt_that_said_the_hold_is_refused_with_the_line_of_the_one_that_stands() {
    let roster = [held("2026-12-17T10:40:01.482113+00:00", "u-1")].roster();
    let said = [typed("u-1", "2026-12-17T10:39:00+00:00", "stop")];
    let refused = roster.hold(
        &spoken("stop", &said),
        Default::default(),
        moment("2026-12-17T10:42:00Z"),
    );
    assert_eq!(refused.map_err(|r| r.reason().to_owned()), Err(standing()));
}

/// Break: refuse every hold while one stands, and what the owner typed before the last stop lifts it.
#[test]
fn a_stop_typed_after_a_go_on_is_not_lifted_by_it() {
    let said = [
        typed("u-1", "2026-12-17T10:39:00+00:00", "stop"),
        typed("u-2", "2026-12-17T10:41:00+00:00", "go on"),
        typed("u-3", "2026-12-17T10:42:00+00:00", "stop"),
    ];
    let first = held("2026-12-17T10:40:00+00:00", "u-1");
    let again = [first.clone()]
        .roster()
        .hold(
            &spoken("stop", &said),
            Default::default(),
            moment("2026-12-17T10:43:00Z"),
        )
        .expect("a hold");
    assert_eq!(again.entry, "u-3");
    let roster = [first, Change::from(again)].roster();
    let lift = roster.lift(&spoken("go on", &said), moment("2026-12-17T10:44:00Z"));
    assert!(lift.is_err());
}

/// A lift takes words typed after the hold began, each prompt once, so a prompt that lifted a member's stop lifts no
/// hold; it clears the hold.
#[test]
fn a_lift_on_words_typed_after_the_hold_clears_it() {
    let hold = held("2026-12-17T10:40:01.482113+00:00", "u-1");
    let before = [typed("u-0", "2026-12-17T10:40:01+00:00", "go on")];
    let refused = [hold.clone()]
        .roster()
        .lift(&spoken("go on", &before), moment("2026-12-17T11:00:00Z"));
    assert_eq!(
        refused.map_err(|r| r.reason().to_owned()),
        Err(untyped(
            " after 2026-12-17 10:40:01 UTC that lifted no hold"
        ))
    );
    let said = [typed("u-2", "2026-12-17T10:59:00+00:00", "go on")];
    let lift = [hold.clone()]
        .roster()
        .lift(
            &spoken("go on", &said),
            moment("2026-12-17T11:00:00.000001Z"),
        )
        .expect("a lift");
    assert_eq!(
        lift.line().expect("a line"),
        r#"{"v": 1, "kind": "lifted", "at": "2026-12-17T11:00:00.000001+00:00", "entry": "u-2", "words": "go on"}"#
    );
    let stopped =
        BTreeMap::from([("local_a1".to_owned(), moment("2026-12-17T10:50:00Z"))]);
    let stop_lift = [hold.clone()]
        .roster()
        .lift_stops(
            &spoken("go on", &said),
            &stopped,
            moment("2026-12-17T11:00:00Z"),
        )
        .expect("a stop lift");
    let roster = [hold, stop_lift].roster();
    assert!(roster.hold.is_some());
    let again = roster.lift(&spoken("go on", &said), moment("2026-12-17T11:01:00Z"));
    assert_eq!(
        again.map_err(|r| r.reason().to_owned()),
        Err(untyped(
            " after 2026-12-17 10:40:01 UTC that lifted no hold"
        ))
    );
    let cleared = [held("2026-12-17T10:40:01.482113+00:00", "u-1"), lift].roster();
    assert_eq!(cleared.hold, None);
}

/// A word from the owner's page lifts once, a hold or a member's stop, and only what began before it was said.
/// Breaks: compare no time, or look at no earlier lift.
#[test]
fn a_word_lifts_once_and_only_what_began_before_it() {
    let hold = held("2026-12-17T10:40:01.482113+00:00", "u-1");
    let now = moment("2026-12-17T11:00:00Z");
    let refused = |answer: Result<Change, Refusal>| {
        answer.expect_err("refused").reason().to_owned()
    };
    let early = word("W-0004", "2026-12-17T10:40:01+00:00");
    assert_eq!(
        refused([hold.clone()].roster().lift(&early, now)),
        "W-0004 was said at 2026-12-17T10:40:01+00:00, and the hold began at 2026-12-17 10:40:01 UTC: a word lifts \
         only what began before it"
    );
    let said = word("W-0005", "2026-12-17T10:59:00+00:00");
    let lift = [hold.clone()].roster().lift(&said, now).expect("a lift");
    assert_eq!(
        lift.line().expect("a line"),
        r#"{"v": 1, "kind": "lifted", "at": "2026-12-17T11:00:00+00:00", "entry": "W-0005", "words": "go on"}"#
    );
    let again = Change::from(Hold {
        at: at("2026-12-17T10:50:00+00:00"),
        entry: "u-2".to_owned(),
        words: "stop".to_owned(),
        except: Default::default(),
    });
    let roster = [hold, lift, again].roster();
    let once = "W-0005 has lifted a hold or a stop already: a word lifts once";
    assert_eq!(refused(roster.lift(&said, now)), once);
    let stops = |began: &str| BTreeMap::from([("local_a1".to_owned(), moment(began))]);
    let stopped = stops("2026-12-17T10:50:00Z");
    assert_eq!(refused(roster.lift_stops(&said, &stopped, now)), once);
    let later = roster.lift_stops(&said, &stops("2026-12-17T10:59:30Z"), now);
    assert!(refused(later).contains("the hold or stop began at 2026-12-17 10:59:30 UTC"));
}

#[test]
fn a_lift_with_no_hold_is_refused() {
    let said = [typed("u-2", "2026-12-17T10:59:00+00:00", "go on")];
    let refused =
        Roster::default().lift(&spoken("go on", &said), moment("2026-12-17T11:00:00Z"));
    assert_eq!(
        refused.map_err(|r| r.reason().to_owned()),
        Err("no hold stands".to_owned())
    );
}

/// A lift of members' stops takes words typed after the newest stop, and names the members and when the owner said it.
/// Break: write its time to the second, as a hire's is, and `at` drops its fraction.
#[test]
fn a_stop_lift_names_its_members_and_when_the_owner_said_it() {
    let stops = BTreeMap::from([
        ("local_b".to_owned(), moment("2026-12-17T11:02:00Z")),
        ("local_a1".to_owned(), moment("2026-12-17T11:00:00Z")),
    ]);
    let early = [typed("u-1", "2026-12-17T11:01:00+00:00", "dev-9 go on")];
    let refused = Roster::default().lift_stops(
        &spoken("dev-9 go on", &early),
        &stops,
        moment("2026-12-17T11:06:00Z"),
    );
    assert_eq!(
        refused.map_err(|r| r.reason().to_owned()),
        Err(untyped(
            " after 2026-12-17 11:02:00 UTC that lifted no hold or stop"
        ))
    );
    let said = [typed(
        "u-3",
        "2026-12-17T11:05:00.250000+00:00",
        "dev-9 go on",
    )];
    let lift = Roster::default()
        .lift_stops(
            &spoken("dev-9 go on", &said),
            &stops,
            moment("2026-12-17T11:06:00.75Z"),
        )
        .expect("a lift");
    assert_eq!(
        lift.line().expect("a line"),
        r#"{"v": 1, "kind": "lifted", "at": "2026-12-17T11:06:00.750000+00:00", "entry": "u-3", "words": "dev-9 go on", "said": "2026-12-17T11:05:00.250000+00:00", "members": ["local_a1", "local_b"]}"#
    );
}

/// A hold that excepts `rows`, begun at `when` under `entry`.
fn held_but(when: &str, entry: &str, rows: &[&str]) -> Change {
    Change::Held {
        at: at(when),
        entry: entry.to_owned(),
        words: "stop".to_owned(),
        except: rows.iter().map(|row| (*row).to_owned()).collect(),
    }
}

/// A lift of the hold at `when`.
fn lifted_at(when: &str, entry: &str) -> Change {
    Change::Lifted {
        at: at(when),
        entry: entry.to_owned(),
        words: "go on".to_owned(),
        stops: None,
    }
}

/// Breaks: drop `except` from the line, and the excepted row is held; read every hold as one of every turn, and a
/// member of an excepted row waits too.
#[test]
fn a_hold_with_excepted_rows_holds_every_other_row() {
    let roster = [held_but(
        "2026-12-17T14:24:00+00:00",
        "u-1",
        &["T-0001/Row"],
    )]
    .roster();

    let hold = roster.hold.expect("the hold stands");

    assert!(!hold.holds("T-0001", "Row"));
    assert!(hold.holds("T-0001", "Other"));
    assert!(!hold.of_every_turn());
    assert_eq!(
        hold.to_string(),
        format!(
            "held by {OWNER} since 2026-12-17 14:24 UTC but for T-0001/Row: no other row is offered, taken, freed or merged, \
             but the review of a request from outside the company is"
        )
    );
}

/// Breaks: look for a row by its own name alone, and a row written into an excepted task later waits; read `T-0001` as the
/// start of `T-00012`; hold a request of an excepted task that is linked for no row; or keep the task's rows in the list
/// beside it.
#[test]
fn a_hold_that_excepts_a_task_lets_every_row_of_it_go_on() {
    let hold = held_but(
        "2026-12-17T14:24:00+00:00",
        "u-1",
        &["T-0001", "T-0001/Row", "T-0002/Row"],
    );
    let hold = [hold].roster().hold.expect("the hold stands");

    assert!(!hold.holds("T-0001", "Written later"));
    assert!(!hold.holds_all("T-0001"));
    assert!(!hold.holds_request("T-0001", &[]));
    assert!(hold.holds("T-00012", "Row"));
    assert!(hold.holds("T-0002", "Other"));
    assert!(hold.holds_request("T-0002", &[]));
    assert!(
        hold.to_string().contains(" but for T-0001, T-0002/Row: "),
        "{hold}"
    );
}

/// Breaks: compare the lists by their names alone, and naming fewer rows of a task that goes on whole asks for newer words;
/// or read a whole task as its rows named so far, and the owner's old words let the rest of it go on.
#[test]
fn a_whole_task_goes_on_only_on_newer_words_and_its_rows_need_none() {
    let typed = [typed(
        "u-0",
        "2026-12-17T14:00:00+00:00",
        "stop all but these",
    )];
    let old = spoken("stop all but these", &typed);
    let now = moment("2026-12-17T15:00:00Z");
    let said_again = |stands: &str, next: &str| {
        let roster = [held_but("2026-12-17T14:24:00+00:00", "u-1", &[stands])].roster();
        roster.hold(&old, [next.to_owned()].into(), now)
    };

    assert!(said_again("T-0001", "T-0001/Row").is_ok());
    assert!(said_again("T-0001/Row", "T-0001").is_err());
    assert!(said_again("T-0001", "T-0002").is_err());
}

/// Break: write `except: []` into a full hold's line, and an older line no longer writes back byte for byte.
#[test]
fn a_hold_line_without_exceptions_is_one_of_every_turn() {
    let line = held("2026-12-17T10:40:00+00:00", "u-1")
        .line()
        .expect("a line");

    let roster = [held("2026-12-17T10:40:00+00:00", "u-1")].roster();

    assert!(!line.contains("except"), "{line}");
    assert!(roster.hold.expect("the hold stands").of_every_turn());
}

/// Breaks: count a hold's hours for a row it excepted, and the row's quiet time shrinks; keep the last hold alone, and the
/// first one's hours count as quiet.
#[test]
fn every_lifted_hold_keeps_its_hours_and_the_rows_it_excepted() {
    let roster = [
        held_but("2026-12-17T10:00:00+00:00", "u-1", &[]),
        lifted_at("2026-12-17T11:00:00+00:00", "u-2"),
        held_but("2026-12-17T12:00:00+00:00", "u-3", &["T-0001/Row"]),
        lifted_at("2026-12-17T14:00:00+00:00", "u-4"),
        held_but("2026-12-17T15:00:00+00:00", "u-5", &[]),
    ]
    .roster();

    let first = (
        moment("2026-12-17T10:00:00Z"),
        moment("2026-12-17T11:00:00Z"),
    );
    let second = (
        moment("2026-12-17T12:00:00Z"),
        moment("2026-12-17T14:00:00Z"),
    );
    assert_eq!(roster.hours_held("Other"), [first, second]);
    assert_eq!(roster.hours_held("Row"), [first]);
}

/// Breaks: let a request linked for no row through, and it merges past the hold; hold one whose rows are all excepted,
/// and the excepted work never merges.
#[test]
fn a_request_merges_through_a_hold_only_for_excepted_rows() {
    let roster = [held_but(
        "2026-12-17T14:24:00+00:00",
        "u-1",
        &["T-0001/Row"],
    )]
    .roster();
    let hold = roster.hold.expect("the hold stands");

    assert!(!hold.holds_request("T-0001", &["Row".to_owned()]));
    assert!(hold.holds_request("T-0001", &["Row".to_owned(), "Other".to_owned()]));
    assert!(hold.holds_request("T-0001", &[]));
}

/// Breaks: ask the first task of a request alone, and a held row of another one merges with it; or let a request that no
/// open task has through.
#[test]
fn a_request_of_two_tasks_waits_for_a_held_row_of_either() {
    let mine = |id: &str, row: &str| {
        let named = PrRow {
            url: pull(URL).into(),
            row: row.to_owned(),
            beside: Vec::new(),
        };
        let created = Created {
            title: id.to_owned(),
            repos: Vec::new(),
            differs: None,
        };
        let bodies = [created.into(), linked(URL), named.into()];
        let events = bodies.into_iter().map(|body| Event {
            at: "2026-12-17T10:00:00+00:00".parse().expect("a moment"),
            session: "local_developer".to_owned(),
            body,
        });
        Task::fold(id, events.collect()).expect("a task")
    };
    let tasks = [mine("T-0001", "Row"), mine("T-0002", "Other")];
    let stopped = |except: &[&str], tasks: &[Task]| {
        let roster = [held_but("2026-12-17T14:24:00+00:00", "u-1", except)].roster();
        roster.hold_of_merge(tasks, &pull(URL)).is_some()
    };
    assert!(stopped(&["T-0001/Row"], &tasks));
    assert!(stopped(&["T-0002/Other"], &tasks));
    assert!(!stopped(&["T-0001/Row", "T-0002/Other"], &tasks));
    assert!(stopped(&["T-0001"], &[]));
}

/// Break: read a staff log that does not read as no hold, and every row is offered while nobody knows.
#[test]
fn a_staff_log_that_does_not_read_holds_every_row() {
    let Err(unread) = "not a line".parse::<Roster>() else {
        panic!("a broken log reads")
    };

    let standing = Standing::Unread(unread);

    assert!(standing.refusal("T-0001", "Row").is_some());
}

/// Break: take any words for a hold that excepts a row, and a yes of the day before loosens a stop of today.
#[test]
fn a_hold_that_lets_a_row_go_on_takes_words_said_after_the_hold_it_loosens() {
    let said = [
        typed("u-0", "2026-12-16T09:00:00+00:00", "yes"),
        typed("u-1", "2026-12-17T14:24:00+00:00", "stop"),
    ];
    let roster = [held("2026-12-17T14:25:00+00:00", "u-1")].roster();
    let open = ["T-0001/Row".to_owned()].into_iter().collect();

    let hold = roster.hold(&spoken("yes", &said), open, moment("2026-12-17T14:30:00Z"));

    assert!(
        hold.is_err(),
        "loosened by a yes of the day before: {hold:?}"
    );
}

/// Breaks: keep the rows of a let-go past the next hold; leave out those that went on before it; begin the hold anew with
/// it; or lift the hold on the words that let one row go.
#[test]
fn rows_let_go_go_on_beside_the_others_until_the_next_hold() {
    let now = moment("2026-12-17T12:00:00Z");
    let said = [typed(
        "u-2",
        "2026-12-17T11:00:00+00:00",
        "7: the lamp goes on. Buy milk.",
    )];
    let mut log = vec![held_but(
        "2026-12-17T10:00:00+00:00",
        "u-1",
        &["T-0001/Row"],
    )];
    for row in ["T-0001/Lamp", "T-0001/Till"] {
        let words = "the lamp  goes on";
        let quoted = Proof::Quoted {
            words,
            before: now,
            typed: &said,
        };
        let let_go = log
            .roster()
            .let_go(&quoted, [row.to_owned()].into(), now)
            .expect("it goes on");
        assert_eq!(
            (let_go.entry.as_str(), let_go.words.as_str()),
            ("u-2", "the lamp goes on")
        );
        log.push(let_go.into());
    }
    let hold = log.roster().hold.expect("the hold stands");
    assert_eq!(hold.at, at("2026-12-17T10:00:00+00:00"));
    let held = |hold: &Hold| {
        ["Row", "Lamp", "Till", "Other"].map(|row| hold.holds("T-0001", row))
    };
    assert_eq!(held(&hold), [false, false, false, true]);
    assert_eq!(
        log.roster().hours_held("Lamp"),
        [(moment("2026-12-17T10:00:00Z"), now)]
    );

    let whole = spoken("7: the lamp goes on. Buy milk.", &said);
    assert!(
        log.roster().lift(&whole, now).is_err(),
        "one row's words lift no hold"
    );

    log.push(held_but(
        "2026-12-17T13:00:00+00:00",
        "u-3",
        &["T-0001/Row"],
    ));
    assert_eq!(
        held(&log.roster().hold.expect("a hold")),
        [false, true, true, true]
    );
}

/// Breaks: take a decision's words from before the hold, from a text the owner pasted, or from inside a longer word; let a
/// row loosen a hold of every turn; or write a line for a row that goes on already.
#[test]
fn a_row_goes_on_only_by_words_typed_after_a_hold_that_lets_rows_go_on() {
    let now = moment("2026-12-17T12:00:00Z");
    let log = [held_but(
        "2026-12-17T10:00:00+00:00",
        "u-1",
        &["T-0001/Row"],
    )];
    let lets = |log: &[Change], row: &str, when: &str, prompt: &str| {
        let said = [typed("u-2", when, prompt)];
        let quoted = Proof::Quoted {
            words: "go on",
            before: now,
            typed: &said,
        };
        log.roster()
            .let_go(&quoted, [row.to_owned()].into(), now)
            .is_ok()
    };
    let (before, after) = ("2026-12-17T09:00:00+00:00", "2026-12-17T11:00:00+00:00");
    assert!(lets(&log, "T-0001/Lamp", after, "Yes, go on with it"));
    for (row, when, prompt) in [
        ("T-0001/Lamp", before, "go on"),
        (
            "T-0001/Lamp",
            after,
            "<pasted_content id=\"1\">go on</pasted_content id=\"1\"> what is this?",
        ),
        ("T-0001/Lamp", after, "the cargo only"),
        ("T-0001/Row", after, "go on"),
    ] {
        assert!(!lets(&log, row, when, prompt), "{row} at {when}: {prompt}");
    }
    let full = [held("2026-12-17T10:00:00+00:00", "u-1")];
    assert!(!lets(&full, "T-0001/Lamp", after, "go on"));
    assert!(!lets(&[], "T-0001/Lamp", after, "go on"));
}

/// Break: count from the words of the hold written last; the owner said another after the words that let the row go.
#[test]
fn a_row_goes_on_only_by_words_said_after_every_hold() {
    let now = moment("2026-12-17T12:00:00Z");
    let said = [
        typed("u-1", "2026-12-17T09:00:00+00:00", "stop"),
        typed("u-2", "2026-12-17T09:30:00+00:00", "the lamp goes on"),
        typed("u-3", "2026-12-17T10:00:00+00:00", "stop"),
        typed("u-4", "2026-12-17T10:30:00+00:00", "the till goes on"),
    ];
    let roster = [
        held_but("2026-12-17T10:01:00+00:00", "u-3", &["T-0001/Row"]),
        held_but("2026-12-17T11:00:00+00:00", "u-1", &["T-0001/Row"]),
    ]
    .roster();
    let lets = |words: &str| {
        roster.let_go(
            &spoken(words, &said),
            ["T-0001/Lamp".to_owned()].into(),
            now,
        )
    };

    assert!(lets("the lamp goes on").is_err());
    assert_eq!(lets("the till goes on").expect("it goes on").entry, "u-4");
}

/// Breaks: count a typed stop from its line, and a word said before that line lets nothing go on; or lift by such a word.
#[test]
fn a_word_lets_a_row_go_on_when_said_after_the_words_of_a_typed_stop() {
    let now = moment("2026-12-17T12:00:00Z");
    let prompts = [typed("u-1", "2026-12-17T10:30:00+00:00", "stop")];
    let roster = [held_but(
        "2026-12-17T10:40:00+00:00",
        "u-1",
        &["T-0001/Row"],
    )]
    .roster();
    let said = |when: &str| Proof::Word {
        id: "W-0002".parse().expect("a word's number"),
        at: at(when),
        typed: "go on",
        prompts: &prompts,
    };
    let lets =
        |proof: &Proof<'_>| roster.let_go(proof, ["T-0001/Lamp".to_owned()].into(), now);
    let between = "2026-12-17T10:35:00+00:00";

    assert_eq!(lets(&said(between)).expect("it goes on").entry, "W-0002");
    assert!(lets(&said("2026-12-17T10:29:00+00:00")).is_err());
    assert!(
        lets(&word("W-0002", between)).is_err(),
        "nobody read the stop's prompt"
    );
    assert!(roster.lift(&said(between), now).is_err());
}

/// Break: let a hold said again with exceptions replace the one before back to its start, and the row it excepted
/// loses the two hours the full hold held it.
#[test]
fn the_hours_before_a_row_was_excepted_were_held() {
    let roster = [
        held_but("2026-12-17T10:00:00+00:00", "u-1", &[]),
        held_but("2026-12-17T12:00:00+00:00", "u-2", &["T-0001/Row"]),
        lifted_at("2026-12-17T14:00:00+00:00", "u-3"),
    ]
    .roster();
    let full = (
        moment("2026-12-17T10:00:00Z"),
        moment("2026-12-17T12:00:00Z"),
    );
    let excepting = (
        moment("2026-12-17T12:00:00Z"),
        moment("2026-12-17T14:00:00Z"),
    );
    assert_eq!(roster.hours_held("Row"), [full]);
    assert_eq!(roster.hours_held("Other"), [full, excepting]);
}
