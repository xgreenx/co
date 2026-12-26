//! `msg.stands` through its served route: the owner's hold first, else a person's stop of the asking member, else none.

use std::{
    fs,
    sync::{
        Arc,
        LazyLock,
    },
};

use co_core::{
    CompanySession,
    Refusal,
    company::OWNER,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route,
    },
};
use co_fixtures::{
    member_name,
    staff::held,
};
use co_messages::{
    answer::{
        Asking,
        Identify,
        Served,
    },
    envelope::StandsRoute,
    msg::stands::{
        Standing,
        Stops,
    },
};
use co_store::store::ReadStore;
use serde_json::value::RawValue;
use tempfile::TempDir;

const ME: &str = "local_me";
const JOINED: &str = "local_joined";
const CALLER: Caller = Caller {
    pid: 4242,
    pid_version: 7,
};
static HELD: LazyLock<String> =
    LazyLock::new(|| held("2026-12-17T10:40:01.482113+00:00", "u-1", "stop all"));

/// A Claude session that joined as `me` asks.
struct Joined;

impl Identify for Joined {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        Ok(Asking {
            name: member_name("me"),
            member: ME.parse().unwrap_or_else(|e| panic!("{e}")),
            session: JOINED.parse().unwrap_or_else(|e| panic!("{e}")),
        })
    }
}

/// A person stopped `me` and no one else.
struct StoppedMe;

impl Stops for StoppedMe {
    fn line(&self, member: &CompanySession) -> Option<String> {
        (member.as_str() == ME).then(|| format!("stopped by {OWNER}: wait for his word"))
    }
}

/// No one is stopped.
struct NoStop;

impl Stops for NoStop {
    fn line(&self, _: &CompanySession) -> Option<String> {
        None
    }
}

/// The store, its roster holding `lines`, and the answer to a `msg.stands` ask over it with `stops`.
fn stands(lines: &[&str], stops: impl Stops + 'static) -> Result<Option<String>, String> {
    let folder: TempDir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(folder.path().join("staff")).unwrap_or_else(|e| panic!("{e}"));
    let log: String = lines.iter().map(|line| format!("{line}\n")).collect();
    fs::write(folder.path().join("staff/events.jsonl"), log)
        .unwrap_or_else(|e| panic!("{e}"));
    let standing = Standing {
        store: Arc::new(ReadStore::folder(folder.path())),
        stops: Arc::new(stops),
    };
    let served = Served::<StandsRoute, _>::of(standing, Arc::new(Joined));
    match served.handle(&CALLER, StandsRoute::NAME, RawValue::NULL) {
        Reply::Answer(answer) => {
            Ok(serde_json::from_str(answer.get()).unwrap_or_else(|e| panic!("{e}")))
        }
        Reply::Refused(reason) => Err(reason),
    }
}

#[test]
fn the_owners_hold_stands_first_even_over_a_stop() {
    assert_eq!(
        stands(&[&HELD], StoppedMe),
        Ok(Some(format!(
            "held by {OWNER} since 2026-12-17 10:40 UTC: wait"
        )))
    );
}

#[test]
fn with_no_hold_a_stop_of_the_asking_member_stands_for_the_session_that_joined_as_it() {
    assert_eq!(
        stands(&[], StoppedMe),
        Ok(Some(format!("stopped by {OWNER}: wait for his word")))
    );
}

#[test]
fn with_neither_nothing_stands() {
    assert_eq!(stands(&[], NoStop), Ok(None));
}

#[test]
fn a_roster_that_does_not_read_refuses() {
    let refused = stands(&["not a roster line"], NoStop).map(|_| ());
    assert!(refused.is_err_and(|reason| reason.contains("roster")));
}
