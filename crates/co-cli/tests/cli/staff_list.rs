//! `co staff list --json`: what it prints of each member's chat beside the staff list.

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
};

use co_core::{
    Presence,
    StaffList,
    StaffRoute,
    StaffRow,
    company::WAKE_MODEL,
    daemon::{
        Request,
        Route as _,
    },
};
use co_fixtures::tasks::TaskFolder;
use co_store::action::{
    ChatsRoute,
    InChat,
};
use serde_json::value::RawValue;

use crate::{
    member::Member,
    ran::short_home,
    stand_in::{
        Answer,
        StandIn,
    },
};

/// The conversation of the caller.
const CLAUDE: &str = "0b7c1d52-6f0e-4a55-9a43-0d1f6f2f4c11";

/// The member with `session` and `name`.
fn row(session: &str, name: &str) -> StaffRow {
    StaffRow {
        session: session.to_owned(),
        name: name.to_owned(),
        role: "developer".to_owned(),
        hired: "2026-12-01".to_owned(),
        state: Presence::Idle,
        since: None,
        unread: 0,
        woke: None,
        limits: Vec::new(),
        older_settings: false,
    }
}

/// Breaks: print the list without what the chats hold; or fail where a daemon does not tell it.
#[test]
fn the_list_says_what_each_chat_holds() -> Result<(), Box<dyn Error>> {
    let chat = InChat {
        action: "developer/work/T-0001/Menu".parse()?,
        task: Some("T-0001".parse()?),
        waits: Some("its review".to_owned()),
    };
    let chats = BTreeMap::from([("local_a".to_owned(), chat)]);
    let of = |session: &str, name: &str, chat: &str| {
        format!(
            r#"{{"session": "{session}", "name": "{name}", "role": "developer", "hired": "2026-12-01", "state": "idle", "unread": 0, "woke": null{chat}}}"#
        )
    };
    let held = r#", "action": "Menu", "waits": "its review""#;
    for (told, first) in [(Some(chats), held), (None, "")] {
        let (folder, home) = (TaskFolder::open(), short_home());
        folder.staffed();
        let stand_in = StandIn {
            home: home.path(),
            tasks: folder.root(),
        };
        stand_in.serve(move |request: Request<Box<RawValue>>| {
            match (request.route.as_str(), &told) {
                (StaffRoute::NAME, _) => Answer::of(&StaffList {
                    v: StaffList::VERSION,
                    staff: vec![row("local_a", "dev-1"), row("local_b", "dev-2")],
                }),
                (ChatsRoute::NAME, Some(chats)) => Answer::of(chats),
                (route, _) => Answer::refused(&format!("no route {route}")),
            }
        });
        let ran = Member {
            home: home.path(),
            store: folder.root(),
            session: "local_manager",
        }
        .co("c-1", &["staff", "list", "--json"], "");
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        let rows = [of("local_a", "dev-1", first), of("local_b", "dev-2", "")];
        assert_eq!(
            ran.out,
            format!("{{\"v\": 1, \"staff\": [{}]}}\n", rows.join(", "))
        );
    }
    Ok(())
}

/// Breaks: call a chat astray that runs as its role does, or not one that runs on another model; say it in another
/// member's row; or say nothing to a caller without a transcript.
#[test]
fn the_caller_s_row_says_what_its_chat_is_to_run_on() -> Result<(), Box<dyn Error>> {
    let answer = |model: &str| {
        format!(
            r#"{{"type":"assistant","timestamp":"2026-12-22T10:02:00Z","effort":"medium","message":{{"id":"msg_1","model":"{model}"}}}}"#
        ) + "\n"
    };
    let right = WAKE_MODEL.to_string();
    let cases = [
        (Some(answer("claude-other")), true),
        (Some(answer(&right)), false),
        (None, false),
    ];
    for (transcript, astray) in cases {
        let (folder, home) = (TaskFolder::open(), short_home());
        folder.staffed();
        if let Some(transcript) = transcript {
            let project = home.path().join(".claude/projects/-made-up");
            fs::create_dir_all(&project)?;
            fs::write(project.join(format!("{CLAUDE}.jsonl")), transcript)?;
        }
        let stand_in = StandIn {
            home: home.path(),
            tasks: folder.root(),
        };
        stand_in.serve(move |request: Request<Box<RawValue>>| {
            match request.route.as_str() {
                StaffRoute::NAME => Answer::of(&StaffList {
                    v: StaffList::VERSION,
                    staff: vec![row("local_a", "dev-1"), row("local_b", "dev-2")],
                }),
                route => Answer::refused(&format!("no route {route}")),
            }
        });
        let ran = Member {
            home: home.path(),
            store: folder.root(),
            session: "local_b",
        }
        .co(CLAUDE, &["staff", "list", "--json"], "");
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        let (_, second) = ran.out.split_once(r#""name": "dev-2""#).ok_or("no dev-2")?;
        let ends = format!(
            r#", "runs_on": {{"model": "{right}", "effort": "medium", "astray": {astray}}}}}]}}"#
        );
        assert!(second.trim_end().ends_with(&ends), "{}{}", ran.out, ran.err);
        assert_eq!(ran.out.matches("runs_on").count(), 1);
    }
    Ok(())
}

/// Breaks: say that the chat of a member in another vendor's program is to run on our model.
#[test]
fn a_member_of_another_program_is_told_of_no_model() -> Result<(), Box<dyn Error>> {
    for (harness, told) in [("claude", 1), ("kimi", 0)] {
        let (folder, home) = (TaskFolder::open(), short_home());
        folder.staffed();
        let stand_in = StandIn {
            home: home.path(),
            tasks: folder.root(),
        };
        stand_in.serve(move |request: Request<Box<RawValue>>| {
            match request.route.as_str() {
                StaffRoute::NAME => Answer::of(&StaffList {
                    v: StaffList::VERSION,
                    staff: vec![row("local_b", "dev-2")],
                }),
                route => Answer::refused(&format!("no route {route}")),
            }
        });
        let member = Member {
            home: home.path(),
            store: folder.root(),
            session: "local_b",
        };
        member.hired_in("dev-2", harness);
        let ran = member.co(CLAUDE, &["staff", "list", "--json"], "");
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        assert_eq!(
            ran.out.matches("runs_on").count(),
            told,
            "{harness}: {}{}",
            ran.out,
            ran.err
        );
    }
    Ok(())
}
