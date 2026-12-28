//! Whom the daemon hands a session of an AWS account.

use std::{
    fs,
    process,
    sync::Arc,
};

use co_cli::cmd::daemon::{
    installed::Installed,
    sessions::{
        AwsSessions,
        LastRead,
    },
};
use co_command::aws::{
    Session,
    SessionRoute,
    Sessions,
    Wanted,
};
use co_core::{
    Build,
    Command,
    CommandRunner,
    Done,
    Env,
    Refusal,
    RunError,
    company::REPOSITORY,
    daemon::{
        Caller,
        Handler as _,
        Reply,
        Route as _,
    },
};
use co_fixtures::{
    Program as _,
    clock::StoppedAt,
    github::Repo as _,
};
use co_messages::answer::{
    Asking,
    Identify,
};
use co_store::origin::NAMED;
use co_sys::Process;
use serde_json::value::to_raw_value;
use tempfile::TempDir;

use crate::other_program::OtherProgram;

/// The table below the main checkout.
const TABLE: &str = "build/aws.toml";

/// Every caller is a member, or none is.
enum Roster {
    Member,
    Nobody,
}

impl Identify for Roster {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        match self {
            Roster::Member => Ok(Asking {
                name: "dev-1".parse().expect("a name"),
                member: "local_1".parse().expect("a session"),
                session: "local_1".parse().expect("a session"),
            }),
            Roster::Nobody => Err(Refusal::new("nobody's session")),
        }
    }
}

/// The sign-in program and curl, which both give a session.
struct Programs;

impl CommandRunner for Programs {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let program = command.argv()[0].clone();
        let stdout = match program.as_str() {
            "curl" => {
                r#"{"AssumeRoleResponse":{"AssumeRoleResult":{"Credentials":{"AccessKeyId":"HANDED","SecretAccessKey":"key","SessionToken":"token","Expiration":1769861700}}}}"#
            }
            _ => {
                r#"{"Version":1,"AccessKeyId":"OWN","SecretAccessKey":"own-key","SessionToken":"own-token","Expiration":"2026-01-31T13:00:00Z"}"#
            }
        };
        Ok(Done {
            program,
            code: Some(0),
            signal: None,
            stdout: stdout.into(),
            stderr: Vec::new(),
        })
    }
}

/// The daemon's handler, in a company whose main names an AWS account.
struct Desk {
    sessions: AwsSessions<Programs, StoppedAt>,
    root: TempDir,
}

impl Desk {
    fn new(callers: Roster) -> Desk {
        let root = tempfile::tempdir().expect("the main checkout");
        let table = Build::compiled()
            .text("aws.toml")
            .expect("the shipped table");
        let folder = root.path();
        fs::create_dir(folder.join("build")).expect("a build folder");
        fs::write(folder.join(TABLE), table).expect("the table");
        folder.init("main");
        let address = format!("https://github.com/{REPOSITORY}.git");
        folder.run(&["remote", "add", "origin", &address]);
        folder.commit_paths(&["build"], "the accounts");
        let mut env = Env::current();
        env.0.insert(NAMED.into(), folder.into());
        let noon = StoppedAt("2026-01-31T12:00:00Z".parse().expect("a time"));
        Desk {
            sessions: AwsSessions {
                sessions: Some(Sessions::of(Programs, noon)),
                main: folder.to_owned(),
                env,
                installed: Installed {
                    identify: Arc::new(callers),
                },
                read: LastRead::default(),
            },
            root,
        }
    }

    /// Writes `text` as the table into the folder of the main checkout.
    fn edit(&self, text: &str) {
        fs::write(self.root.path().join(TABLE), text).expect("the table");
    }

    /// The reply to the process `pid`, which wants a session of `profile`.
    fn ask(&self, pid: u32, profile: &str) -> Result<Session, String> {
        let caller = Caller {
            pid: pid.cast_signed(),
            pid_version: Process(pid.cast_signed()).version().unwrap_or(0),
        };
        let wanted = Wanted {
            profile: profile.to_owned(),
        };
        let ask = to_raw_value(&wanted).expect("an ask");
        match self.sessions.handle(&caller, SessionRoute::NAME, &ask) {
            Reply::Answer(answer) => {
                Ok(serde_json::from_str(answer.get()).expect("an answer"))
            }
            Reply::Refused(why) => Err(why),
        }
    }
}

/// Break: hand out the session that the daemon signs in with.
#[test]
fn a_member_gets_a_session_of_a_profile_in_the_table() {
    let session = Desk::new(Roster::Member)
        .ask(process::id(), "test")
        .expect("a session");
    assert_eq!(session.access_key_id, "HANDED");
}

/// Break: answer without a look at the caller's program.
#[test]
fn another_program_gets_no_session() {
    let other = OtherProgram::runs();
    let refused = Desk::new(Roster::Member).ask(other.id(), "test");
    let why = refused.expect_err("a refusal");
    assert!(why.contains("the installed co alone"), "{why}");
}

/// AWS's own log would name nobody. Break: hand one out under a name that the caller's chain does not give.
#[test]
fn a_caller_that_is_no_member_gets_no_session() {
    let why = Desk::new(Roster::Nobody)
        .ask(process::id(), "test")
        .expect_err("a refusal");
    assert_eq!(why, "nobody's session");
}

/// Break: sign in for a daemon that tries a version over a copy of the store.
#[test]
fn a_daemon_over_a_copy_hands_out_no_session() {
    let mut desk = Desk::new(Roster::Member);
    desk.sessions.sessions = None;
    let why = desk.ask(process::id(), "test").expect_err("a refusal");
    assert!(why.contains("over a copy of the store"), "{why}");
}

/// Break: answer as if no profile fitted.
#[test]
fn a_company_without_the_table_hands_out_none() {
    let desk = Desk::new(Roster::Member);
    fs::remove_file(desk.root.path().join(TABLE)).expect("no table");
    desk.root.path().commit_paths(&["build"], "no accounts");
    let why = desk.ask(process::id(), "test").expect_err("a refusal");
    assert!(why.contains("the company has no aws.toml"), "{why}");
}

/// The table names a program that the daemon starts, and what cuts a session. Breaks: read it in the folder; or hand out by
/// the table that was fetched before.
#[test]
fn a_table_counts_once_main_holds_it() {
    let desk = Desk::new(Roster::Member);
    let shipped = Build::compiled()
        .text("aws.toml")
        .expect("the shipped table");
    desk.edit(&shipped.replace("[profile.test]", "[profile.other]"));
    let why = desk
        .ask(process::id(), "other")
        .expect_err("nobody reviewed it");
    assert!(why.contains("no profile \"other\""), "{why}");
    desk.ask(process::id(), "test").expect("main has it");

    desk.root.path().commit_paths(&["build"], "another name");
    desk.ask(process::id(), "other").expect("a session");
    let why = desk
        .ask(process::id(), "test")
        .expect_err("main has it no more");
    assert!(why.contains("no profile \"test\""), "{why}");
}

/// What a commit holds never changes. Break: read the table at each ask.
#[test]
fn a_table_that_was_read_is_not_read_again() {
    let mut desk = Desk::new(Roster::Member);
    let bin = tempfile::tempdir().expect("a folder");
    let git = Env::current().real_tool("git", bin.path());
    let calls = bin.path().join("calls");
    let noting = format!(
        "#!/bin/sh\necho \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
        calls.display(),
        git.display()
    );
    bin.path()
        .join("git")
        .script(&noting)
        .expect("a git that notes");
    let path = format!("{}:/usr/bin:/bin", bin.path().display());
    desk.sessions.env.0.insert("PATH".into(), path.into());
    let reads = || {
        let calls = fs::read_to_string(&calls).unwrap_or_default();
        calls.matches(TABLE).count()
    };

    desk.ask(process::id(), "test").expect("a session");
    assert_eq!(reads(), 2, "whether it is there, and what it holds");
    desk.ask(process::id(), "test").expect("a session");
    assert_eq!(reads(), 2);
}
