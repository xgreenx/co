//! The two chats that suites move between conversations.

use std::{
    error::Error,
    fs,
};

use co_core::Home;
use co_fixtures::{
    Suite,
    github::Repo as _,
    two_chats::{
        FILE,
        PART,
        READER,
        Versions,
        WORKER,
        staff_log,
    },
};
use co_store::roster::Roster;
use serde::de::IgnoredAny;

/// Break: give both one action or one conversation; or let the log name one that has no transcript.
#[test]
fn each_chat_has_its_action_and_its_transcript() -> Result<(), Box<dyn Error>> {
    let suite = Suite::open()?;
    let home = Home::at(suite.root());
    let roster: Roster = staff_log().parse()?;
    for chat in [WORKER, READER] {
        chat.talk(&home)?;
        let holding = roster.holding(&chat.action());
        let [held] = holding.as_slice() else {
            panic!("one chat has {}: {holding:?}", chat.action);
        };
        assert_eq!(held.session, chat.session);
        assert_eq!(held.conversation, chat.conversation);
        let text = fs::read_to_string(chat.transcript(&home))?;
        assert!(text.contains(r#""type":"tool_use""#), "{text}");
        for line in text.lines() {
            serde_json::from_str::<IgnoredAny>(line)?;
        }
        let part = serde_json::to_string(PART)?;
        assert_eq!(text.contains(&part), chat == READER);
    }
    Ok(())
}

/// Break: commit one version, and nothing is new to the reader.
#[test]
fn the_request_goes_on_by_a_line_a_version() -> Result<(), Box<dyn Error>> {
    let suite = Suite::open()?;
    let clone = suite.root().join("clone");
    let versions = Versions::commit(&clone)?;
    assert_eq!(clone.head(), versions.second.to_string());
    for (from, to) in [
        (&versions.base, &versions.first),
        (&versions.first, &versions.second),
    ] {
        let count = clone.run(&["diff", "--numstat", from.as_str(), to.as_str()]);
        assert_eq!(count, format!("1\t0\t{FILE}"));
    }
    Ok(())
}
