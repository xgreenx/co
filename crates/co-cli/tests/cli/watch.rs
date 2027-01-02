//! `co next` on the command line, over co-fixtures' staffed task in a `CO_STORE` folder: the caller's moves as the
//! owner watch reads them and the asks its daemon names, with no GitHub read; and `co github`.

use std::{
    error::Error,
    fs::{
        self,
        Permissions,
    },
    io::{
        Read as _,
        Write as _,
    },
    net::{
        Ipv4Addr,
        TcpListener,
        TcpStream,
    },
    os::unix::fs::PermissionsExt as _,
    path::Path,
    process::{
        Child,
        Command,
        Stdio,
    },
    sync::Arc,
};

use co_cli::cmd::watch::HeldMemoryLines;
use co_core::{
    At,
    Decision,
    Home,
    Verdict,
    daemon::{
        HeldMemory,
        MemoryKind,
        MemoryTable,
        Request,
        StoreId,
    },
};
use co_fixtures::{
    Program as _,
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
    ring::{
        STARTS_WITHIN,
        Said,
    },
    settings::settings,
    stand_in::{
        Answer,
        StandIn,
    },
};

use co_sys::Bytes;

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

/// A running `co webhook`, stopped with this value.
struct Webhook(Child);

impl Drop for Webhook {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Two companies on one computer, each with its own `port` in `app.toml`, hear their deliveries side by side. Break: listen
/// on the port of today, and the second one is turned away.
#[test]
fn two_companies_hear_their_webhooks_side_by_side() -> Result<(), Box<dyn Error>> {
    let free = || TcpListener::bind((Ipv4Addr::LOCALHOST, 0));
    let held = [free()?, free()?];
    let ports = [held[0].local_addr()?.port(), held[1].local_addr()?.port()];
    drop(held);
    let homes = [short_home(), short_home()];
    let mut running = Vec::new();
    for (home, port) in homes.iter().zip(ports) {
        let root = home.path().canonicalize()?;
        for folder in ["main/bin", "main/build", "tasks", "office-work/watcher"] {
            fs::create_dir_all(root.join(folder))?;
        }
        let program = root.join("main/bin/co-test");
        program.copy_of(Path::new(env!("CARGO_BIN_EXE_co")))?;
        fs::write(root.join("main/bin/co-test.toml"), settings("main"))?;
        fs::write(root.join("main/build/company.toml"), "[company]\n")?;
        let app = format!("id = 7\nkey = \"/none\"\nport = {port}\n[installations]\n");
        fs::write(root.join("main/build/app.toml"), app)?;
        let secret = root.join("office-work/watcher/github-webhook-secret");
        fs::write(&secret, "5a".repeat(32))?;
        fs::set_permissions(&secret, Permissions::from_mode(0o600))?;
        let mut child = Command::new(&program)
            .arg("webhook")
            .env("HOME", &root)
            .env("CO_STORE", root.join("tasks"))
            .env("RUST_LOG", "info")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        let said = Said::of(child.stderr.take().ok_or("its errors")?);
        running.push(Webhook(child));
        said.until("co webhook: listening", STARTS_WITHIN)?;
    }
    for port in ports {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
        stream.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer)?;
        assert!(answer.starts_with("HTTP/1.1 4"), "{port}: {answer}");
    }
    Ok(())
}

/// Breaks: say nothing of the daemon's memory before the daemon wrote its first eight minutes down; or nothing where none
/// answers.
#[test]
fn costs_says_that_no_daemon_tells_its_memory() {
    let case = Case::new();
    let ran = case.runs(&["costs"], "developer");
    let refused = "co costs: the daemon wrote no eight minutes down yet";
    assert!(
        ran.code == Some(1) && ran.err.contains(refused),
        "{}",
        ran.err
    );
    let unread = "what the daemon holds now: not read: ";
    assert!(ran.out.contains(unread), "{}", ran.out);
}

/// Breaks: name a table by its entries alone; give the sum for the largest; or print nothing where no table holds anything.
#[test]
fn what_the_daemon_holds_is_a_line_for_each_table() {
    let mut held = HeldMemory {
        footprint: Some(5_000_000),
        tables: Vec::new(),
    };
    let lines = |held: &HeldMemory| HeldMemoryLines(held).to_string();
    let empty = lines(&held);
    assert!(empty.contains("- no table holds anything yet\n"), "{empty}");

    let table = MemoryTable {
        kind: MemoryKind::GitHubFiles,
        entries: 2,
        open: Some(1),
        bytes: 3_000_000,
        largest: Some(2_000_000),
    };
    held.tables = vec![table];
    let of = |bytes| Bytes(bytes);
    assert_eq!(
        lines(&held),
        format!(
            "footprint {}\n- github file diffs: 2 entries, 1 open or not told yet, {}, the largest {}\n- not counted yet: {}\n",
            of(5_000_000),
            of(3_000_000),
            of(2_000_000),
            of(2_000_000)
        )
    );
    held.tables[0].entries = 1;
    assert!(lines(&held).contains(": 1 entry, "));
}

/// Break: add it to the folder that all companies of a home shared.
#[test]
fn a_command_s_time_lies_in_the_folder_of_its_company() {
    let case = Case::new();
    case.daemon(Vec::new());
    let home = Home::at(case.home.path());
    let id = StoreId::of(case.folder.root()).expect("the store's id");
    let shared = home.state().join("costs");
    let own = home.members_dir(&id).join("costs");
    for folder in [&shared, &own] {
        fs::create_dir_all(folder).expect("the folder");
    }
    let ran = case.next("developer");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    let lines = fs::read_to_string(own.join("commands.log")).expect("its time");
    assert!(
        lines.lines().count() == 1 && lines.contains("\tnext\t"),
        "{lines}"
    );
    assert!(!shared.join("commands.log").exists());
}
