//! `msg.whoami`: the member the daemon takes the caller for, through the same identification every route uses.

use std::sync::Arc;

use co_core::Refusal;
use co_core::daemon::{Caller, Handler, Reply};
use co_fixtures::member_name;
use co_messages::answer::{Asking, Identify, Served};
use co_messages::envelope::WhoamiRoute;
use co_messages::msg::whoami::Whoami;
use serde_json::value::RawValue;

const CALLER: Caller = Caller {
    pid: 4242,
    pid_version: 7,
};

/// A Claude session that joined as the developer, or a caller above which no session runs.
struct Joined(bool);

impl Identify for Joined {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        if !self.0 {
            return Err(Refusal::new("no Claude Code process runs above the caller"));
        }
        Ok(Asking {
            name: member_name("dev-1"),
            member: "local_dev".parse().unwrap_or_else(|e| panic!("{e}")),
            session: "local_joined".parse().unwrap_or_else(|e| panic!("{e}")),
        })
    }
}

fn whoami(joined: bool) -> Reply<Box<RawValue>> {
    Served::<WhoamiRoute, _>::of(Whoami, Arc::new(Joined(joined))).handle(&CALLER, "msg.whoami", RawValue::NULL)
}

#[test]
fn whoami_answers_the_member_the_daemon_takes_the_caller_for_and_the_session_it_asks_in() {
    let answer = match whoami(true) {
        Reply::Answer(answer) => serde_json::from_str::<Asking>(answer.get()).unwrap_or_else(|e| panic!("{e}")),
        Reply::Refused(reason) => panic!("{reason}"),
    };
    let joined = Joined(true).asking(&CALLER).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(answer, joined);
}

#[test]
fn whoami_refuses_a_caller_it_cannot_name_with_the_reason() {
    match whoami(false) {
        Reply::Answer(answer) => panic!("named an unknown caller: {answer}"),
        Reply::Refused(reason) => assert!(
            reason.contains("no Claude Code process runs above the caller"),
            "{reason}"
        ),
    }
}
