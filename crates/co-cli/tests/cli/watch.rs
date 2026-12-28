//! `co next` on the command line, over co-fixtures' staffed task in a `CO_STORE` folder: the caller's moves as the
//! owner watch reads them and the asks its daemon names, with no GitHub read; and `co github`.

use std::{
    process::Command,
    sync::Arc,
};

use co_core::{
    At,
    Decision,
    Home,
    Verdict,
    daemon::{
        Request,
        StoreId,
    },
};
use co_fixtures::{
    github::{
        Answer as Says,
        ScriptedGh,
    },
    member_name,
    tasks::{
        TaskFolder,
        URL,
        session,
        verdict_of,
    },
};
use co_github::{
    Counts,
    GitHub as _,
    Part,
};
use co_messages::{
    envelope::MessageId,
    queue::Item,
};
use co_watch::{
    duty::{
        Duty as _,
        Records,
    },
    githubcalls::{
        CallLog,
        GitHubCalls,
        RanOut,
    },
};
use jiff::Timestamp;
use serde::de::IgnoredAny;
use tempfile::TempDir;

use crate::{
    ran::{
        Ran,
        short_home,
    },
    stand_in::{
        Answer,
        StandIn,
    },
};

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
        let home = short_home();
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
        self.runs(&["next"], key)
    }

    /// `co <args>` run by the member `local_<key>`.
    fn runs(&self, args: &[&str], key: &str) -> Ran {
        Ran::of(
            Command::new(env!("CARGO_BIN_EXE_co"))
                .args(args)
                .env_clear()
                .env("PATH", std::env::var_os("PATH").unwrap_or_default())
                .env("HOME", self.home.path())
                .env("CO_STORE", self.folder.root())
                .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{key}")),
        )
    }
}

/// The developer's self-review at HEAD sends the PR to the auditor and the team lead; the auditor's `co next` names it
/// beside the ask its daemon holds, and the developer's says nothing waits.
#[test]
fn next_prints_the_callers_moves_and_asks() {
    let case = Case::new();
    let own = Verdict {
        required: vec![
            vec!["security-auditor".to_owned()],
            vec!["team-lead".to_owned()],
        ]
        .into(),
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
        left: Vec::new(),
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

/// Break: read the calls of another store, or need a daemon that runs.
#[test]
fn github_prints_what_the_store_s_daemon_wrote_down() {
    let case = Case::new();
    let none = case.runs(&["github"], "developer");
    assert_eq!(
        (none.code, none.out.as_str()),
        (
            Some(0),
            "The daemon asked GitHub nothing in the last hour.\n"
        ),
        "{}",
        none.err
    );

    let id = StoreId::of(case.folder.root()).expect("the store's id");
    let log = CallLog::of(&Records::of(&Home::at(case.home.path()), &id));
    let script = ScriptedGh::new(&[
        Says::ok(r#"{"default_branch": "main"}"#),
        Says::failed("gh: no answer"),
    ]);
    let counts = Counts::default();
    let github = Arc::new(script.gh().counted_in(counts.clone()));
    let mut duty = GitHubCalls::new(counts, Arc::clone(&github), log);
    let repo = "o/r".parse().expect("a repo");
    Part::route("next")
        .does(|| github.repo_default_branch(&repo))
        .expect("a branch");
    duty.pass(&mut RanOut::default(), Timestamp::now())
        .expect("a pass");

    let hour = case.runs(&["github"], "developer");
    assert_eq!(
        hour.out,
        "the login gh holds, the last hour: 1 calls, 0 refused\n  route next: 1; repository 1\n"
    );
    let day = case.runs(&["github", "--day"], "developer");
    assert!(
        day.out.contains("the last day: 1 calls")
            && day.out.contains("by the hour, UTC: "),
        "{}",
        day.out
    );
}
