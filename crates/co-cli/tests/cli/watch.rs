//! `co next` on the command line, over co-fixtures' staffed task in a `COMPANY_TASKS` folder: the caller's moves as the
//! owner watch reads them and the asks its daemon names, with no GitHub read.

use std::process::Command;

use co_core::daemon::Request;
use co_core::{At, Decision, Verdict};
use co_fixtures::member_name;
use co_fixtures::tasks::{TaskFolder, URL, session, verdict_of};
use co_messages::envelope::MessageId;
use co_messages::queue::Item;
use serde::de::IgnoredAny;
use tempfile::TempDir;

use crate::stand_in::{Answer, StandIn};

/// What one `co` run ended in.
struct Ran {
    code: Option<i32>,
    out: String,
    err: String,
}

/// co-fixtures' staffed task and a home short enough for a socket.
struct Case {
    folder: TaskFolder,
    task: String,
    home: TempDir,
}

impl Case {
    fn new() -> Case {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let home = tempfile::Builder::new()
            .prefix("co")
            .tempdir_in("/tmp")
            .expect("a short home");
        Case { folder, task, home }
    }

    /// A stand-in daemon at the store's socket that answers every request with `queue`.
    fn daemon(&self, queue: Vec<Item>) {
        let stand_in = StandIn {
            home: self.home.path(),
            tasks: self.folder.root(),
        };
        stand_in.serve(move |_: Request<IgnoredAny>| Answer::of(&queue));
    }

    /// `co next` run by the member `local_<key>`.
    fn next(&self, key: &str) -> Ran {
        let ran = Command::new(env!("CARGO_BIN_EXE_co"))
            .arg("next")
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.home.path())
            .env("COMPANY_TASKS", self.folder.root())
            .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{key}"))
            .output()
            .expect("co runs");
        Ran {
            code: ran.status.code(),
            out: String::from_utf8(ran.stdout).expect("text"),
            err: String::from_utf8(ran.stderr).expect("text"),
        }
    }
}

/// The developer's self-review at HEAD sends the PR to the auditor and the team lead; the auditor's `co next` names it
/// beside the ask its daemon holds, and the developer's says nothing waits.
#[test]
fn next_prints_the_callers_moves_and_asks() {
    let case = Case::new();
    let own = Verdict {
        required: vec![vec!["security-auditor".to_owned()], vec!["team-lead".to_owned()]],
        ..verdict_of("developer", Decision::Approve)
    };
    case.folder
        .append(&case.task, &session("local_developer"), own.into(), None)
        .expect("the self-review");
    let ask = Item::Ask {
        id: "M-0042".parse::<MessageId>().expect("an id"),
        from: member_name("dev-4"),
        at: "2026-12-18T10:00:00+00:00".parse::<At>().expect("a moment"),
        review: None,
    };
    case.daemon(vec![ask]);

    let ran = case.next("security-auditor");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    assert_eq!(
        ran.out,
        format!(
            "move: {} {URL}: your verdict (security-auditor, team-lead missing)\nask: M-0042 from dev-4, unanswered\n",
            case.task
        )
    );
    let ran = case.next("developer");
    assert_eq!(
        (ran.code, ran.out.as_str()),
        (Some(0), "ask: M-0042 from dev-4, unanswered\n")
    );
}

/// Without the daemon the queue does not read, and `co next` says so instead of printing moves without the asks.
#[test]
fn next_refuses_without_the_daemon() {
    let case = Case::new();
    let ran = case.next("security-auditor");
    assert_ne!(ran.code, Some(0));
    assert_eq!(ran.out, "");
    assert!(ran.err.contains("cannot read your queue"), "{}", ran.err);
}
