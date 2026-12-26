//! An answer served as its route's handler: the ask parsed, its member named, then the answer or the refusal.

use std::sync::{
    Arc,
    atomic::{
        AtomicU32,
        Ordering,
    },
};

use co_core::{
    Refusal,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route,
    },
};
use co_fixtures::member_name;
use co_messages::answer::{
    Answer,
    Asking,
    Identify,
    Served,
};
use serde_json::value::{
    RawValue,
    to_raw_value,
};

/// `test.greet`: a name in, a greeting out.
struct Greet;

impl Route for Greet {
    const NAME: &'static str = "test.greet";
    type Ask = String;
    type Answer = String;
}

/// Greets its asker by name, and refuses an empty ask. Counts the asks it answered.
#[derive(Default)]
struct Greeter {
    answered: Arc<AtomicU32>,
}

impl Answer<Greet> for Greeter {
    fn answer(&self, asking: &Asking, ask: String) -> Result<String, Refusal> {
        self.answered.fetch_add(1, Ordering::SeqCst);
        if ask.is_empty() {
            return Err(Refusal::new("nothing to greet"));
        }
        Ok(format!("{ask}, {}", asking.name))
    }
}

/// Runs in dev-14's session.
const KNOWN: Caller = Caller {
    pid: 4242,
    pid_version: 7,
};

/// Runs in no member's session.
const STRANGER: Caller = Caller {
    pid: 5151,
    pid_version: 1,
};

/// Names [`KNOWN`] dev-14, and refuses any other asker. Counts the callers it walked.
#[derive(Default)]
struct Roster {
    walked: AtomicU32,
}

impl Identify for Roster {
    fn asking(&self, caller: &Caller) -> Result<Asking, Refusal> {
        self.walked.fetch_add(1, Ordering::SeqCst);
        if *caller != KNOWN {
            return Err(Refusal::new(format!(
                "pid {} runs in no member's session",
                caller.pid
            )));
        }
        Ok(Asking {
            name: member_name("dev-14"),
            member: "local_22222222-3333-4444-8555-666666666666"
                .parse()
                .unwrap_or_else(|e| panic!("{e}")),
            session: "local_22222222-3333-4444-8555-666666666666"
                .parse()
                .unwrap_or_else(|e| panic!("{e}")),
        })
    }
}

/// A [`Greeter`] served for [`Roster`]'s members, with both counters in reach.
struct Desk {
    served: Served<Greet, Greeter>,
    roster: Arc<Roster>,
    answered: Arc<AtomicU32>,
}

impl Desk {
    fn new() -> Desk {
        let greeter = Greeter::default();
        let answered = Arc::clone(&greeter.answered);
        let roster = Arc::new(Roster::default());
        let identify: Arc<dyn Identify> = roster.clone();
        Desk {
            served: Served::of(greeter, identify),
            roster,
            answered,
        }
    }

    /// The reply to `name` from `caller`'s own process, read back in the route's types.
    fn ask(&self, caller: &Caller, name: &str) -> Reply<String> {
        self.ask_line(
            caller,
            &to_raw_value(name).unwrap_or_else(|e| panic!("{e}")),
        )
    }

    /// The reply to `ask` as the wire carries it, from `caller`'s own process, read back in the route's types.
    fn ask_line(&self, caller: &Caller, ask: &RawValue) -> Reply<String> {
        let reply = self.served.handle(caller, Greet::NAME, ask);
        let line = serde_json::to_string(&reply).unwrap_or_else(|e| panic!("{e}"));
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line}"))
    }

    fn walked(&self) -> u32 {
        self.roster.walked.load(Ordering::SeqCst)
    }

    fn answered(&self) -> u32 {
        self.answered.load(Ordering::SeqCst)
    }
}

#[test]
fn an_ask_is_answered_for_the_member_its_caller_runs_in() {
    let desk = Desk::new();
    assert_eq!(desk.served.routes(), [Greet::NAME]);
    assert_eq!(
        desk.ask(&KNOWN, "hello"),
        Reply::Answer("hello, dev-14".into())
    );
}

#[test]
fn a_malformed_ask_is_refused_before_its_caller_is_walked() {
    let desk = Desk::new();
    let reply = desk.ask_line(&KNOWN, RawValue::TRUE);
    assert!(
        matches!(&reply, Reply::Refused(reason) if reason.starts_with("no test.greet ask: ")),
        "{reply:?}"
    );
    assert_eq!((desk.walked(), desk.answered()), (0, 0));
}

#[test]
fn a_caller_in_no_members_session_is_refused_and_never_answered() {
    let desk = Desk::new();
    assert_eq!(
        desk.ask(&STRANGER, "hello"),
        Reply::Refused("pid 5151 runs in no member's session".into())
    );
    assert_eq!((desk.walked(), desk.answered()), (1, 0));
}

#[test]
fn an_answers_refusal_reaches_its_caller() {
    let desk = Desk::new();
    assert_eq!(
        desk.ask(&KNOWN, ""),
        Reply::Refused("nothing to greet".into())
    );
}
