//! What the daemon does with a write that a command hands over.

use std::{
    slice,
    sync::{
        Arc,
        Mutex,
    },
};

use co_cli::{
    Lands,
    cmd::daemon::writes::Writes,
};
use co_core::{
    Env,
    Refusal,
    daemon::{
        Caller,
        Handler as _,
        Reply,
        Route as _,
    },
};
use co_fixtures::tasks::{
    AT,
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
use co_store::{
    log::LogRow,
    store::{
        Hand,
        Handed,
        REPAIR,
        Store,
        StoreError,
        Way,
    },
};
use serde::Serialize;
use serde_json::value::to_raw_value;

pub(crate) const CALLER: Caller = Caller {
    pid: 1,
    pid_version: 1,
};

/// The member that each caller is; none for a caller of no session.
pub(crate) struct Seat(pub(crate) Option<&'static str>);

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

/// The daemon's handler as the one who applies a store's writes, and what it answered last.
struct Applier {
    writes: Writes,
    answered: Arc<Mutex<Option<Applied>>>,
}

impl Way for Applier {
    fn hand(&self, handed: &Handed) -> Result<Hand, StoreError> {
        let ask = to_raw_value(handed).expect("an ask");
        let answer = match self.writes.handle(&CALLER, WriteRoute::NAME, &ask) {
            Reply::Answer(answer) => {
                serde_json::from_str(answer.get()).expect("an answer")
            }
            Reply::Refused(why) => panic!("{why}"),
        };
        *self.answered.lock().expect("the answer") = Some(answer);
        Ok(Hand::Kept)
    }
}

/// A gripe named once more, and who names it.
#[derive(Serialize)]
struct Gripe {
    v: u8,
    kind: &'static str,
    id: &'static str,
    opens: bool,
    at: &'static str,
    by: &'static str,
    text: &'static str,
}

impl LogRow for Gripe {
    const FOLDER: &'static str = "gripes";
}

impl Seat {
    /// What the daemon answers this caller for a gripe of `by`.
    fn gripes(self, folder: &TaskFolder, by: &'static str) -> Applied {
        let store = Arc::clone(folder.shared());
        let answered = Arc::default();
        let applier = Applier {
            writes: Writes {
                staff: Arc::new(KeptStaff::of(Arc::clone(store.reading()))),
                store,
                identify: Arc::new(self),
            },
            answered: Arc::clone(&answered),
        };
        let gripe = Gripe {
            v: 1,
            kind: "again",
            id: "G-0001",
            opens: false,
            at: AT,
            by,
            text: "The queue is long.",
        };
        Store::folder(folder.root())
            .handing(applier)
            .write(|write| write.add_rows(slice::from_ref(&gripe), "gripe"))
            .expect("a write");
        let answered = answered.lock().expect("the answer").take();
        answered.expect("a write that was handed over")
    }
}

/// Breaks: go by the line's own word on who writes; or apply the write of a caller that is no member.
#[test]
fn a_write_is_applied_for_the_member_that_the_kernel_names() {
    let folder = TaskFolder::open();
    folder.create("a task", &session("local_a"));
    let kept = Seat(Some("local_a")).gripes(&folder, "local_a");
    assert_eq!(kept, Applied::Took(Hand::Kept));
    let posing = Seat(Some("local_a")).gripes(&folder, "local_b");
    assert!(
        matches!(&posing, Applied::Refused(why) if why.contains("local_b")),
        "{posing:?}"
    );
    let nobody = Seat(None).gripes(&folder, "local_a");
    assert!(matches!(nobody, Applied::Refused(_)), "{nobody:?}");
    let lines = folder.store().read_log("gripes").expect("the log");
    assert_eq!(lines.lines().count(), 1);
}

/// Breaks: let a command write by itself in a store that holds something; ask the daemon for a new store's first write;
/// take an empty reason for a repair; or let any member repair.
#[test]
fn the_daemon_lands_all_but_a_new_stores_first_write_and_a_repair() {
    let env = |why: &str| Env([(REPAIR.into(), why.into())].into());
    let unasked = || panic!("nobody asks who repairs");
    let lands = |new, env: &Env| Lands::of(new, env, unasked).expect("no repair");
    assert_eq!(lands(false, &Env::default()), Lands::ByDaemon);
    assert_eq!(lands(false, &env("")), Lands::ByDaemon);
    assert_eq!(lands(true, &Env::default()), Lands::Here);

    let repair = |lead| Lands::of(false, &env("a cut line"), || Ok(lead));
    assert_eq!(repair(true).expect("a lead's repair"), Lands::Here);
    let refused = repair(false).expect_err("a member's repair").to_string();
    assert!(refused.contains(REPAIR), "{refused}");
}
