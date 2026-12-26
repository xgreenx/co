//! What the daemon does with a write that a command hands over.

use std::sync::Arc;

use co_cli::cmd::daemon::writes::Writes;
use co_core::{
    Refusal,
    daemon::{
        Caller,
        Handler as _,
        Reply,
        Route as _,
    },
};
use co_fixtures::tasks::{
    TaskFolder,
    session,
};
use co_messages::{
    answer::{
        Asking,
        Identify,
    },
    members::KeptStaff,
};
use co_review::hands::{
    Applied,
    WriteRoute,
};
use co_store::store::Hand;
use serde_json::value::RawValue;

const CALLER: Caller = Caller {
    pid: 1,
    pid_version: 1,
};

/// The member that each caller is; none for a caller of no session.
struct Seat(Option<&'static str>);

impl Identify for Seat {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        let id = self.0.ok_or_else(|| Refusal::new("no session"))?;
        Ok(Asking {
            name: "dev-1".parse().expect("a name"),
            member: id.parse().expect("a session"),
            session: id.parse().expect("a session"),
        })
    }
}

/// What the daemon answers `seat` for a gripe of `by`.
fn applied(folder: &TaskFolder, seat: Option<&'static str>, by: &str) -> Applied {
    let store = Arc::clone(folder.shared());
    let writes = Writes {
        staff: Arc::new(KeptStaff::of(Arc::clone(store.reading()))),
        store,
        identify: Arc::new(Seat(seat)),
    };
    let ask = format!(
        r#"{{"read":{{}},"names":null,"added":[["gripes/events.jsonl","{{\"kind\":\"added\",\"by\":\"{by}\"}}\n"]],"replaced":[],"status":{{}},"kinds":["gripes: gripe"]}}"#
    );
    let ask = RawValue::from_string(ask).expect("an ask");
    match writes.handle(&CALLER, WriteRoute::NAME, &ask) {
        Reply::Answer(answer) => serde_json::from_str(answer.get()).expect("an answer"),
        Reply::Refused(why) => panic!("{why}"),
    }
}

/// Breaks: go by the line's own word on who writes; or refuse a caller of no session, whose command then writes nothing.
#[test]
fn a_write_is_applied_for_the_member_that_the_kernel_names() {
    let folder = TaskFolder::open();
    folder.create("a task", &session("local_a"));
    let kept = applied(&folder, Some("local_a"), "local_a");
    assert_eq!(kept, Applied::Took(Hand::Kept));
    let posing = applied(&folder, Some("local_a"), "local_b");
    assert!(matches!(posing, Applied::Refused(_)), "{posing:?}");
    let nobody = applied(&folder, None, "local_a");
    assert!(matches!(nobody, Applied::Nobody(_)), "{nobody:?}");
    let lines = folder.store().read_log("gripes").expect("the log");
    assert_eq!(lines.lines().count(), 1);
}
